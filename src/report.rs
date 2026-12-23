//! Runs a report file in a worker and gives what a page shows of it.
//!
//!   spec      the table a report file returns from `report { ... }`; see `prelude.lua`
//!   query     the params of a request as text, by name, e.g. `least=5`
//!   dataset   a function of the params in `data` that gives a stream, by its name;
//!             `data = function(p) ... end` is the one dataset `data`
//!   rows      what a dataset gives for the query, as JSON objects
//!   view      what a page draws of one dataset, named by its `from`: a chart, a grid
//!             or a stat; or a row of views side by side
//!   pick      a param that a click on a chart sets, to the clicked value of the
//!             column of the same name: chart.bar { pick = "region" }
//!   brush     two date params that dragging across a chart's time sets, to the
//!             first and last day dragged over: chart.line { brush = { "since", "until" } }
//!
//! NOTE: each run reads the file again, so a report changes as soon as its file does.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use hawk::script::Program;
use mlua::{Function, Table, Value};
use serde_json::{Map, Value as Json};

use crate::format::Format;
use crate::pool::Worker;

/// The most rows of a dataset that a page shows. A dataset that gives more says that
/// it was cut.
pub const SHOWN: u64 = 1000;

/// A param, with its text in the query, or its default.
pub struct Param {
    pub name: String,
    pub label: String,
    pub kind: Kind,
    pub text: String,
    pub default: String,
    /// The choices of a `Kind::Choice`.
    pub options: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Number,
    Date,
    Choice,
}

pub struct View {
    pub title: Option<String>,
    /// The share of its row a view takes, against the others' spans.
    pub span: u32,
    pub shape: Shape,
}

pub enum Shape {
    Row(Vec<View>),
    Chart(Chart),
    Grid(Grid),
    Stat(Stat),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Mark {
    Bar,
    Line,
    Area,
    Point,
    /// Cells of `x` by `y`, shaded by the number in `color`.
    Heatmap,
}

pub struct Chart {
    pub from: String,
    pub mark: Mark,
    pub x: String,
    pub y: String,
    pub color: Option<String>,
    pub height: Option<u32>,
    pub pick: Option<String>,
    pub brush: Option<(String, String)>,
}

pub struct Grid {
    pub from: String,
    /// The columns shown, or all of them.
    pub columns: Option<Vec<String>>,
    /// The columns whose cells have a bar as long as the number against the column's
    /// largest.
    pub bars: Vec<String>,
}

/// One number, from the first row of `from`.
pub struct Stat {
    pub from: String,
    pub value: String,
    pub label: Option<String>,
    /// A column of the change in the value, as a fraction, with what it is against.
    pub change: Option<String>,
    pub against: Option<String>,
    pub trend: Option<Trend>,
}

/// A small line of `y` over `x`, under a stat.
pub struct Trend {
    pub from: String,
    pub x: String,
    pub y: String,
}

pub struct Report {
    pub name: String,
    pub title: String,
    pub params: Vec<Param>,
    pub datasets: Vec<String>,
    pub views: Vec<View>,
    /// How to write the numbers of a column, by its name: `format = { revenue = "$,.0f" }`.
    pub formats: Vec<(String, Format)>,
    /// What a page calls a column, by its name: `labels = { avg_order = "Average order" }`.
    pub labels: Vec<(String, String)>,
}

impl Report {
    pub fn format(&self, column: &str) -> Option<&Format> {
        self.formats
            .iter()
            .find(|(name, _)| name == column)
            .map(|(_, format)| format)
    }

    /// The label of `column`, or its name with spaces for `_` and a capital first.
    pub fn label(&self, column: &str) -> String {
        if let Some((_, label)) = self.labels.iter().find(|(name, _)| name == column) {
            return label.clone();
        }
        let mut chars = column.replace('_', " ").chars().collect::<Vec<_>>();
        if let Some(first) = chars.first_mut() {
            *first = first.to_ascii_uppercase();
        }
        chars.into_iter().collect()
    }

    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|param| param.name == name)
    }
}

/// A report run for a query. `data` is an error, with what the reader is told, if the
/// params could not be read, and each dataset's rows are one if it failed, so that the
/// page still shows the params to change and the views that worked.
pub struct Ran {
    pub report: Report,
    pub data: Result<Data, String>,
}

/// The rows of each dataset, by its name, in the order of `Report::datasets`.
pub type Data = Vec<(String, Result<Rows, String>)>;

impl Ran {
    pub fn rows(&self, dataset: &str) -> Option<&Result<Rows, String>> {
        let data = self.data.as_ref().ok()?;
        data.iter().find(|(name, _)| name == dataset).map(|(_, rows)| rows)
    }
}

pub struct Rows {
    /// Each name that a row has, in the order first seen.
    pub columns: Vec<String>,
    pub rows: Vec<Map<String, Json>>,
    /// Whether the dataset gave more than `SHOWN` rows.
    pub cut: bool,
}

/// Whether `name` is safe in a URL path: only letters, digits, `_` and `-`.
fn named(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The file of the report `name` in `dir`, whose name is `named()` so that one from a
/// URL cannot reach outside `dir`.
pub fn file(dir: &Path, name: &str) -> Result<PathBuf> {
    let path = dir.join(format!("{name}.lua"));
    if !named(name) || !path.is_file() {
        bail!("no report is called {name:?}");
    }
    Ok(path)
}

/// The names of the reports in `dir`, sorted.
pub fn names(dir: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "lua") {
            if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                names.push(stem.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}

/// The report at `path`, without running its datasets.
pub fn describe(worker: &Worker, name: &str, path: &Path) -> Result<Report> {
    let (report, _) = load(worker, name, path, &[])?;
    Ok(report)
}

/// The report at `path`, with each of its datasets run for `query`.
pub fn run(worker: &Worker, name: &str, path: &Path, query: &[(String, String)]) -> Result<Ran> {
    let (report, spec) = load(worker, name, path, query)?;
    let data = match params(worker, &report) {
        Ok(params) => {
            let mut data = Vec::new();
            for dataset in &report.datasets {
                let rows = rows(worker, &spec, dataset, &params).map_err(|error| hawk::script::message(&error));
                data.push((dataset.clone(), rows));
            }
            Ok(data)
        }
        Err(error) => Err(hawk::script::message(&error)),
    };
    Ok(Ran { report, data })
}

/// Every row of the dataset `dataset` of the report at `path`, run for `query`, in
/// `format`.
pub fn export(
    worker: &Worker,
    name: &str,
    path: &Path,
    query: &[(String, String)],
    dataset: &str,
    format: hawk::format::Format,
) -> Result<Vec<u8>> {
    let (report, spec) = load(worker, name, path, query)?;
    if !report.datasets.iter().any(|known| known == dataset) {
        bail!("{name} has no data called {dataset:?}");
    }
    let params = params(worker, &report)?;
    let stream = stream(worker, &spec, dataset, &params)?;
    let body = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let look = hawk::format::Look {
        array: true,
        pretty: Some(false),
        header: Some(true),
        ..Default::default()
    };
    stream.write_to(hawk::io::Shared(body.clone()), format, look)?;
    let body = body.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    Ok(body.clone())
}

/// Runs the file, and reads its spec, with each param's text from `query`.
fn load(worker: &Worker, name: &str, path: &Path, query: &[(String, String)]) -> Result<(Report, Table)> {
    let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let returned = worker.engine.run(&Program {
        name: format!("@{}", path.display()),
        text,
    })?;
    let Some(Value::Table(spec)) = returned.into_iter().next() else {
        bail!("{name}: a report file returns report {{ ... }}");
    };
    let title = spec.get::<Option<String>>("title")?.unwrap_or_else(|| name.to_string());
    let mut params = Vec::new();
    if let Some(list) = spec.get::<Option<Table>>("params")? {
        for options in list.sequence_values::<Table>() {
            params.push(param(&options?, query)?);
        }
    }
    let datasets = datasets(&spec)?;
    let mut formats = Vec::new();
    for (column, pattern) in pairs(&spec, "format")? {
        formats.push((column, Format::parse(&pattern)?));
    }
    let mut report = Report {
        name: name.to_string(),
        title,
        params,
        datasets,
        views: Vec::new(),
        formats,
        labels: pairs(&spec, "labels")?,
    };
    if let Some(list) = spec.get::<Option<Table>>("view")? {
        for options in list.sequence_values::<Table>() {
            let view = view(&options?, &report)?;
            report.views.push(view);
        }
    }
    Ok((report, spec))
}

/// The names of the datasets in the spec's `data`, in the order written.
fn datasets(spec: &Table) -> Result<Vec<String>> {
    let wanted = "a report has data = function(params) ... end, or a table of such functions by name";
    match spec.get::<Value>("data")? {
        Value::Function(_) => Ok(vec!["data".to_string()]),
        Value::Table(table) => {
            let mut names = Vec::new();
            for pair in table.pairs::<String, Value>() {
                let (name, value) = pair?;
                if !named(&name) {
                    bail!("data {name:?} is named with only letters, digits, _ and -");
                }
                if !value.is_function() {
                    bail!("data {name:?} is a function(params) ... end, not {}", value.type_name());
                }
                names.push(name);
            }
            if names.is_empty() {
                bail!("{wanted}");
            }
            Ok(names)
        }
        _ => bail!("{wanted}"),
    }
}

/// The text keys and values of the table `key` of `spec`, in the order written.
fn pairs(spec: &Table, key: &str) -> Result<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    if let Some(table) = spec.get::<Option<Table>>(key)? {
        for pair in table.pairs::<String, String>() {
            pairs.push(pair.with_context(|| format!("{key} is a table of text by column"))?);
        }
    }
    Ok(pairs)
}

fn param(options: &Table, query: &[(String, String)]) -> Result<Param> {
    let name: String = options
        .get::<Option<String>>(1)?
        .ok_or_else(|| anyhow!("a param is named first, as in param.number {{ \"least\" }}"))?;
    let kind = match options.get::<String>("kind")?.as_str() {
        "text" => Kind::Text,
        "number" => Kind::Number,
        "date" => Kind::Date,
        "choice" => Kind::Choice,
        other => bail!("{name}: no param is of kind {other:?}"),
    };
    let default = match options.get::<Value>("default")? {
        Value::Nil => String::new(),
        default => default.to_string()?,
    };
    let text = match query.iter().rev().find(|(given, _)| *given == name) {
        Some((_, text)) => text.clone(),
        None => default.clone(),
    };
    let mut choices = Vec::new();
    if let Some(list) = options.get::<Option<Table>>("options")? {
        for choice in list.sequence_values::<Value>() {
            choices.push(choice?.to_string()?);
        }
    }
    Ok(Param {
        label: options.get::<Option<String>>("label")?.unwrap_or_else(|| name.clone()),
        name,
        kind,
        text,
        default,
        options: choices,
    })
}

fn view(options: &Table, report: &Report) -> Result<View> {
    let title = options.get::<Option<String>>("title")?;
    let span = options.get::<Option<u32>>("span")?.unwrap_or(1).max(1);
    let shape = match options.get::<String>("view")?.as_str() {
        "row" => {
            let mut views = Vec::new();
            for child in options.sequence_values::<Table>() {
                views.push(view(&child?, report)?);
            }
            Shape::Row(views)
        }
        "chart" => Shape::Chart(chart(options, report)?),
        "grid" => Shape::Grid(Grid {
            from: from(options, report)?,
            columns: list(options, "columns")?,
            bars: list(options, "bars")?.unwrap_or_default(),
        }),
        "stat" => {
            let example = "stat { trend = { x = \"day\", y = \"revenue\" } }";
            let trend = match options.get::<Option<Table>>("trend")? {
                Some(trend) => Some(Trend {
                    from: from(&trend, report)?,
                    x: column(&trend, "x", example)?,
                    y: column(&trend, "y", example)?,
                }),
                None => None,
            };
            Shape::Stat(Stat {
                from: from(options, report)?,
                value: column(options, "value", "stat { value = \"revenue\" }")?,
                label: options.get("label")?,
                change: options.get("change")?,
                against: options.get("against")?,
                trend,
            })
        }
        other => bail!("there is no view {other:?}"),
    };
    Ok(View { title, span, shape })
}

fn chart(options: &Table, report: &Report) -> Result<Chart> {
    let mark = match options.get::<String>("mark")?.as_str() {
        "bar" => Mark::Bar,
        "line" => Mark::Line,
        "area" => Mark::Area,
        "point" => Mark::Point,
        "heatmap" => Mark::Heatmap,
        other => bail!("there is no chart.{other}"),
    };
    let example = "chart.bar { x = \"country\", y = \"revenue\" }";
    let color = options.get::<Option<String>>("color")?;
    if mark == Mark::Heatmap && color.is_none() {
        bail!("a heatmap shades its cells by a column, as in chart.heatmap {{ x = \"month\", y = \"country\", color = \"revenue\" }}");
    }
    let pick = options.get::<Option<String>>("pick")?;
    if let Some(pick) = &pick {
        if report.param(pick).is_none() {
            bail!("a chart picks a param of the report, and there is no param {pick:?}");
        }
    }
    let brush = match list(options, "brush")? {
        None => None,
        Some(names) => {
            let [first, last] = names.as_slice() else {
                bail!("a chart brushes two date params, as in brush = {{ \"since\", \"until\" }}");
            };
            for name in [first, last] {
                if report.param(name).is_none_or(|param| param.kind != Kind::Date) {
                    bail!("a chart brushes date params of the report, and there is no date param {name:?}");
                }
            }
            Some((first.clone(), last.clone()))
        }
    };
    Ok(Chart {
        from: from(options, report)?,
        mark,
        x: column(options, "x", example)?,
        y: column(options, "y", example)?,
        color,
        height: options.get("height")?,
        pick,
        brush,
    })
}

/// The dataset that a view's `from` names, which a report of one dataset need not.
fn from(options: &Table, report: &Report) -> Result<String> {
    let datasets = &report.datasets;
    match options.get::<Option<String>>("from")? {
        Some(name) if datasets.contains(&name) => Ok(name),
        Some(name) => bail!("there is no data {name:?}, only {}", datasets.join(", ")),
        None if datasets.len() == 1 => Ok(datasets[0].clone()),
        None => bail!(
            "a view of a report with several datasets names one, as in from = {:?}",
            datasets[0]
        ),
    }
}

fn column(options: &Table, key: &str, example: &str) -> Result<String> {
    options
        .get::<Option<String>>(key)?
        .ok_or_else(|| anyhow!("a view names its {key} column, as in {example}"))
}

fn list(options: &Table, key: &str) -> Result<Option<Vec<String>>> {
    let Some(table) = options.get::<Option<Table>>(key)? else {
        return Ok(None);
    };
    let mut items = Vec::new();
    for item in table.sequence_values::<String>() {
        items.push(item.with_context(|| format!("{key} is a list of names"))?);
    }
    Ok(Some(items))
}

/// The params table that a dataset is given, each param read as its kind.
fn params(worker: &Worker, report: &Report) -> Result<Table> {
    let params = worker.engine.lua().create_table()?;
    for param in &report.params {
        let kind = match param.kind {
            Kind::Text | Kind::Choice => "text",
            Kind::Number => "number",
            Kind::Date => "date",
        };
        let value = worker
            .read
            .call::<Value>((kind, param.text.as_str()))
            .map_err(|error| match error {
                mlua::Error::RuntimeError(message) => anyhow!("{}: {message}", param.label),
                error => anyhow!("{}: {error}", param.label),
            })?;
        params.set(param.name.as_str(), value)?;
    }
    Ok(params)
}

/// The stream that the dataset `name` gives for `params`.
fn stream(worker: &Worker, spec: &Table, name: &str, params: &Table) -> Result<hawk::stream::Stream> {
    let function: Function = match spec.get::<Value>("data")? {
        Value::Function(function) => function,
        Value::Table(table) => table.get(name)?,
        _ => bail!("a report has no data"),
    };
    let returned: Value = function.call(params)?;
    worker
        .engine
        .stream(&returned)?
        .ok_or_else(|| anyhow!("data {name:?} gives a stream, not {}", returned.type_name()))
}

/// The first `SHOWN` rows of the dataset `name` for `params`.
fn rows(worker: &Worker, spec: &Table, name: &str, params: &Table) -> Result<Rows> {
    let stream = stream(worker, spec, name, params)?;
    let mut rows = Vec::new();
    let mut columns: Vec<String> = Vec::new();
    for row in stream.head(SHOWN + 1).collect()? {
        let Json::Object(row) = serde_json::from_str::<Json>(&row.text())? else {
            bail!("data {name:?} gives rows of named columns");
        };
        for name in row.keys() {
            if !columns.contains(name) {
                columns.push(name.clone());
            }
        }
        rows.push(row);
    }
    let cut = rows.len() as u64 > SHOWN;
    rows.truncate(SHOWN as usize);
    Ok(Rows { columns, rows, cut })
}
