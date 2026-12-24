//! Runs a report file in a worker and reads what a page shows of it.
//!
//!   spec      the table a report file returns from `report { ... }`; see `prelude.lua`
//!   view      what a page draws: a chart, grid, stat, crosstab or text, each of one dataset
//!             that its `from` names; or a row, column, section or tabs of views
//!   key       where a view is among the views, e.g. "2.0" for the first view of the
//!             third, which the page tells it from the others by
//!   pick      the param that a click on a chart sets, with its control's `pick()`, to
//!             the clicked mark's value of the column of the same name
//!   brush     the param that dragging across a chart sets, with its control's `brush()`,
//!             to the first and last values of `x` dragged over
//!   detail    a dataset of the rows behind one of a view's rows, which a click on the
//!             row shows in a drawer: dataset { function(p, row) ... end }
//!   link      a URL that a click on a row or mark of a view goes to, with `{column}`
//!             replaced by its value: link = "/r/customer?id={customer_id}"
//!
//! NOTE: each run reads the file again, so a report changes as soon as its file does.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, bail, Context, Result};
use hawk::script::Program;
use mlua::{Table, Value};
use serde_json::{Map, Value as Json};

use crate::control::{self, Params};
use crate::data::{self, Dataset, Defaults};
use crate::format::Format;
use crate::pool::Worker;

pub struct View {
    pub key: String,
    pub title: Option<String>,
    /// The share of its row a view takes, against the others' spans.
    pub span: u32,
    /// Text under the title, of what the view shows.
    pub note: Option<String>,
    pub shape: Shape,
}

pub enum Shape {
    Row(Vec<View>),
    Column(Vec<View>),
    /// Views by tab, of which only those of the tab shown run.
    Tabs {
        name: String,
        tabs: Vec<(String, Vec<View>)>,
        shown: usize,
    },
    /// Views under a title that hides them when clicked.
    Section {
        open: bool,
        views: Vec<View>,
    },
    /// Markdown, whose HTML is escaped.
    Text(String),
    Chart(Box<Chart>),
    Grid(Grid),
    Stat(Stat),
    Pivot(Pivot),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Bar,
    Line,
    Area,
    Point,
    /// Cells of `x` by `y`, shaded by the number in `color`.
    Heatmap,
    /// Slices of the number `y` by the category `x`; `donut` cuts out the middle.
    Pie,
    /// Counts of the numbers of `x` in `bins` ranges.
    Histogram,
    /// The spread of the numbers of `y` in each category of `x`.
    Box,
    /// A bar of `y` for each stage `x`, centred, as narrowing steps.
    Funnel,
    /// The changes `y` of each step `x`, as bars from the running total before them.
    Waterfall,
    /// Bars of `y` and a line of `line`, which share the axis.
    Combo,
    /// Countries shaded by `color`, whose `key` is a name or ISO code; or points at
    /// `lat` and `lon`, sized by `size`.
    Map,
}

pub struct Chart {
    pub from: String,
    pub mark: Mark,
    pub x: Option<String>,
    pub y: Option<String>,
    pub color: Option<String>,
    pub size: Option<String>,
    /// A column whose values each get a small chart of their own.
    pub facet: Option<String>,
    pub height: Option<u32>,
    pub pick: Option<String>,
    pub brush: Option<String>,
    /// How bars and areas of series stack: "zero", "normalize" or "none".
    pub stack: Option<String>,
    /// Lines across the chart at given values, as of a target.
    pub rules: Vec<Rule>,
    /// Whether a line of the linear regression of `y` on `x` is drawn.
    pub trend: bool,
    pub bins: Option<u32>,
    pub donut: bool,
    pub line: Option<String>,
    pub key: Option<String>,
    pub lat: Option<String>,
    pub lon: Option<String>,
    /// What a waterfall calls the bar of its total; no bar if `None`.
    pub total: Option<String>,
    pub link: Option<String>,
    pub detail: Option<String>,
}

/// A line across a chart at `value` of the axis `axis`, "x" or "y".
pub struct Rule {
    pub axis: &'static str,
    pub value: Json,
    pub label: Option<String>,
}

pub struct Grid {
    pub from: String,
    /// The columns shown, or all of them.
    pub columns: Option<Vec<String>>,
    /// The columns whose cells have a bar as long as the number against the column's
    /// largest.
    pub bars: Vec<String>,
    /// The columns whose cells are shaded by their number.
    pub heat: Vec<String>,
    /// Whether a last row adds up each column of numbers.
    pub totals: bool,
    /// How many rows a page of the grid shows, or all of them.
    pub page: Option<u32>,
    /// URLs that a click on a column's cell goes to, by column.
    pub links: Vec<(String, String)>,
    /// Whether the first column stays in view as the grid scrolls across.
    pub freeze: bool,
    pub detail: Option<String>,
    pub link: Option<String>,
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
    /// The value it aims for, as a bar of how near it is.
    pub target: Option<f64>,
}

/// A small line of `y` over `x`, under a stat.
pub struct Trend {
    pub from: String,
    pub x: String,
    pub y: String,
}

/// A cross-tab of `values` by `rows` down and `columns` across, with subtotals for each
/// level of `rows`.
pub struct Pivot {
    pub from: String,
    pub rows: Vec<String>,
    pub columns: Vec<String>,
    pub values: Vec<(String, How)>,
    pub totals: bool,
    pub heat: bool,
    /// How many levels of `rows` are open at first.
    pub open: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    Sum,
    Avg,
    Count,
    Min,
    Max,
}

impl How {
    pub fn name(self) -> &'static str {
        match self {
            How::Sum => "sum",
            How::Avg => "avg",
            How::Count => "count",
            How::Min => "min",
            How::Max => "max",
        }
    }
}

pub struct Report {
    pub name: String,
    pub title: String,
    pub description: Option<String>,
    pub views: Vec<View>,
    /// How to write the numbers of a column, by its name: `format = { revenue = "$,.0f" }`.
    pub formats: Vec<(String, Format)>,
    /// What a page calls a column, by its name: `labels = { avg_order = "Average order" }`.
    pub labels: Vec<(String, String)>,
    /// Whether a change to a param waits for the Apply button.
    pub apply: bool,
    /// How often an open page runs the report again.
    pub refresh: Option<Duration>,
}

impl Report {
    /// The datasets that views show as the detail of a row, which are given the row.
    pub fn details(&self) -> Vec<String> {
        fn walk(views: &[View], found: &mut Vec<String>) {
            for view in views {
                match &view.shape {
                    Shape::Row(views) | Shape::Column(views) | Shape::Section { views, .. } => walk(views, found),
                    Shape::Tabs { tabs, .. } => tabs.iter().for_each(|(_, views)| walk(views, found)),
                    Shape::Chart(chart) if chart.detail.is_some() => found.extend(chart.detail.clone()),
                    Shape::Grid(Grid {
                        detail: Some(detail), ..
                    }) => found.push(detail.clone()),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.views, &mut found);
        found
    }

    /// The names of the report's tabs views, each with the titles of its tabs.
    pub fn tabs(&self) -> Vec<(String, Vec<String>)> {
        fn walk(views: &[View], found: &mut Vec<(String, Vec<String>)>) {
            for view in views {
                match &view.shape {
                    Shape::Row(views) | Shape::Column(views) | Shape::Section { views, .. } => walk(views, found),
                    Shape::Tabs { name, tabs, .. } => {
                        found.push((name.clone(), tabs.iter().map(|(title, _)| title.clone()).collect()));
                        tabs.iter().for_each(|(_, views)| walk(views, found));
                    }
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.views, &mut found);
        found
    }

    pub fn format(&self, column: &str) -> Option<&Format> {
        self.formats
            .iter()
            .find(|(name, _)| name == column)
            .map(|(_, format)| format)
    }

    /// The label of `column`, or its name made `pretty()`.
    pub fn label(&self, column: &str) -> String {
        match self.labels.iter().find(|(name, _)| name == column) {
            Some((_, label)) => label.clone(),
            None => pretty(column),
        }
    }
}

/// A report file run, with its params read for a query.
pub struct Loaded {
    pub report: Report,
    pub tables: Vec<Table>,
    pub datasets: Vec<Dataset>,
    pub params: Params,
    /// The query, with its event applied.
    pub query: Vec<(String, String)>,
    /// What tells this file's runs of its datasets from others in the cache.
    pub key: String,
}

impl Loaded {
    /// The URL of the report for its params.
    pub fn url(&self) -> String {
        let query = encode(&self.params.query());
        match query.is_empty() {
            true => format!("/r/{}", self.report.name),
            false => format!("/r/{}?{query}", self.report.name),
        }
    }
}

/// `name` with spaces for `_` and a capital first.
pub fn pretty(name: &str) -> String {
    let mut chars = name.replace('_', " ").chars().collect::<Vec<_>>();
    if let Some(first) = chars.first_mut() {
        *first = first.to_ascii_uppercase();
    }
    chars.into_iter().collect()
}

/// `pairs` as the text of a URL's query.
pub fn encode(pairs: &[(String, String)]) -> String {
    fn escape(text: &str) -> String {
        let mut escaped = String::new();
        for byte in text.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => escaped.push(byte as char),
                b' ' => escaped.push('+'),
                _ => escaped.push_str(&format!("%{byte:02X}")),
            }
        }
        escaped
    }
    pairs
        .iter()
        .map(|(key, value)| format!("{}={}", escape(key), escape(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Whether `name` is safe in a URL path: only letters, digits, `_` and `-`.
pub fn named(name: &str) -> bool {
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
            if let Some(stem) = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .filter(|stem| named(stem))
            {
                names.push(stem.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}

/// A Lua value as JSON, for a widget's props.
pub fn json(value: &Value) -> Result<Json> {
    Ok(match value {
        Value::Nil => Json::Null,
        Value::Boolean(value) => Json::Bool(*value),
        Value::Integer(number) => Json::from(*number),
        Value::Number(number) => serde_json::Number::from_f64(*number)
            .map(Json::Number)
            .unwrap_or(Json::Null),
        Value::String(text) => Json::String(text.to_str()?.to_string()),
        Value::Table(table) => {
            if table.raw_len() > 0 {
                let mut list = Vec::new();
                for value in table.sequence_values::<Value>() {
                    list.push(json(&value?)?);
                }
                Json::Array(list)
            } else {
                let mut map = Map::new();
                for pair in table.pairs::<String, Value>() {
                    let (key, value) = pair?;
                    map.insert(key, json(&value)?);
                }
                Json::Object(map)
            }
        }
        other => Json::String(other.to_string()?),
    })
}

/// Runs the report file at `path`, and reads its params from `query`.
pub fn load(worker: &Worker, name: &str, path: &Path, query: &[(String, String)]) -> Result<Loaded> {
    let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let returned = worker.engine.run(&Program {
        name: format!("@{}", path.display()),
        text: text.clone(),
    })?;
    let Some(Value::Table(spec)) = returned.into_iter().next() else {
        bail!("{name}: a report file returns report {{ ... }}");
    };
    let modified = std::fs::metadata(path)?.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let key = format!("{name}\u{0}{modified:?}\u{0}{}", text.len());
    let defaults = Defaults::of(&spec)?;
    let datasets = data::datasets(&spec, defaults)?;
    let tables = control::tables(&spec)?;
    let query = control::apply(worker, &tables, query)?;
    let params = control::read(worker, name, &tables, &query)?;
    let mut formats = Vec::new();
    for (column, pattern) in pairs(&spec, "format")? {
        formats.push((
            column.clone(),
            Format::parse(&pattern).with_context(|| format!("the format of {column}"))?,
        ));
    }
    let refresh = match spec.get::<Value>("refresh")? {
        Value::Nil | Value::Boolean(false) => None,
        value => Some(data::duration(&value).context("refresh")?.max(Duration::from_secs(1))),
    };
    let mut report = Report {
        name: name.to_string(),
        title: spec.get::<Option<String>>("title")?.unwrap_or_else(|| name.to_string()),
        description: spec.get("description")?,
        views: Vec::new(),
        formats,
        labels: pairs(&spec, "labels")?,
        apply: spec.get::<Option<String>>("apply")?.as_deref() == Some("button"),
        refresh,
    };
    let reader = Reader {
        datasets: &datasets,
        tables: &tables,
        tabs: &params.tabs,
    };
    if let Some(list) = spec.get::<Option<Table>>("view")? {
        let list: Table = worker.resolve.call((list, params.values.clone()))?;
        report.views = reader.views(&list, "")?;
    }
    Ok(Loaded {
        report,
        tables,
        datasets,
        params,
        query,
        key,
    })
}

/// The text keys and values of the table `key` of `spec`, in the order written.
fn pairs(spec: &Table, key: &str) -> Result<Vec<(String, String)>> {
    let mut pairs = Vec::new();
    if let Some(table) = spec.get::<Option<Table>>(key)? {
        for pair in table.pairs::<String, String>() {
            pairs.push(pair.with_context(|| format!("{key} is a table of text by name"))?);
        }
    }
    Ok(pairs)
}

/// What the views of a report are read against: its datasets, params and tabs shown.
struct Reader<'a> {
    datasets: &'a [Dataset],
    tables: &'a [Table],
    tabs: &'a [(String, String)],
}

impl Reader<'_> {
    /// The views in the list `list`, without those whose `when` is false.
    fn views(&self, list: &Table, key: &str) -> Result<Vec<View>> {
        self.list(list, key, 0)
    }

    /// The views in `list` after its first `skip`.
    fn list(&self, list: &Table, key: &str, skip: usize) -> Result<Vec<View>> {
        let mut views = Vec::new();
        for (place, options) in list.sequence_values::<Value>().enumerate().skip(skip) {
            let options = match options? {
                Value::Table(options) => options,
                Value::String(text) => {
                    views.push(View {
                        key: join(key, place),
                        title: None,
                        span: 1,
                        note: None,
                        shape: Shape::Text(text.to_str()?.to_string()),
                    });
                    continue;
                }
                Value::Nil | Value::Boolean(false) => continue,
                other => bail!(
                    "a view is a table such as chart.bar {{ ... }}, not {}",
                    other.type_name()
                ),
            };
            if options.get::<Option<String>>("view")?.is_none() {
                continue;
            }
            if let Value::Boolean(false) = options.get::<Value>("when")? {
                continue;
            }
            let key = join(key, place);
            let view = self
                .view(&options, &key)
                .with_context(|| match options.get::<Option<String>>("title") {
                    Ok(Some(title)) => format!("view {title:?}"),
                    _ => format!("view {key}"),
                })?;
            views.push(view);
        }
        Ok(views)
    }

    fn view(&self, options: &Table, key: &str) -> Result<View> {
        let kind = options.get::<String>("view")?;
        let mut title = options.get::<Option<String>>("title")?;
        let shape = match kind.as_str() {
            "row" => Shape::Row(self.views(options, key)?),
            "column" => Shape::Column(self.views(options, key)?),
            "section" => {
                if title.is_none() {
                    title = options.get::<Option<String>>(1)?;
                }
                let views = self.children(options, key)?;
                Shape::Section {
                    open: !options.get::<bool>("closed")?,
                    views,
                }
            }
            "tabs" => {
                let name = options
                    .get::<Option<String>>("name")?
                    .unwrap_or_else(|| format!("tabs{}", key.replace('.', "-")));
                if !named(&name) {
                    bail!("tabs {name:?} are named with only letters, digits, _ and -");
                }
                let mut tabs = Vec::new();
                for (place, tab) in options.sequence_values::<Table>().enumerate() {
                    let tab = tab?;
                    if tab.get::<Option<String>>("view")?.as_deref() != Some("tab") {
                        bail!("tabs are a list of tab {{ \"Title\", ... }}");
                    }
                    let tab_title = tab
                        .get::<Option<String>>(1)?
                        .ok_or_else(|| anyhow!("a tab is titled first, as tab {{ \"Customers\", ... }}"))?;
                    let views = self.children(&tab, &join(key, place))?;
                    tabs.push((tab_title, views));
                }
                let wanted = format!("~{name}");
                let shown = self
                    .tabs
                    .iter()
                    .find(|(tab, _)| *tab == wanted)
                    .and_then(|(_, title)| tabs.iter().position(|(known, _)| known == title))
                    .unwrap_or(0);
                Shape::Tabs { name, tabs, shown }
            }
            "text" => match options.get::<Value>(1)? {
                Value::String(text) => Shape::Text(text.to_str()?.to_string()),
                Value::Nil => Shape::Text(String::new()),
                other => bail!("text is markdown, not {}", other.type_name()),
            },
            "chart" => Shape::Chart(Box::new(self.chart(options)?)),
            "grid" => Shape::Grid(Grid {
                from: self.from(options)?,
                columns: list(options, "columns")?,
                bars: list(options, "bars")?.unwrap_or_default(),
                heat: list(options, "heat")?.unwrap_or_default(),
                totals: options.get::<bool>("totals")?,
                page: options.get("page")?,
                links: pairs(options, "links")?,
                freeze: options.get::<bool>("freeze")?,
                detail: self.detail(options)?,
                link: options.get("link")?,
            }),
            "stat" => {
                let example = "stat { trend = { x = \"day\", y = \"revenue\" } }";
                let trend = match options.get::<Option<Table>>("trend")? {
                    Some(trend) => Some(Trend {
                        from: self.from(&trend)?,
                        x: column(&trend, "x", example)?,
                        y: column(&trend, "y", example)?,
                    }),
                    None => None,
                };
                Shape::Stat(Stat {
                    from: self.from(options)?,
                    value: column(options, "value", "stat { value = \"revenue\" }")?,
                    label: options.get("label")?,
                    change: options.get("change")?,
                    against: options.get("against")?,
                    trend,
                    target: options.get("target")?,
                })
            }
            "crosstab" => Shape::Pivot(self.pivot(options)?),
            "tab" => bail!("a tab is in tabs {{ ... }}"),
            other => bail!("there is no view {other:?}"),
        };
        Ok(View {
            key: key.to_string(),
            title,
            span: options.get::<Option<u32>>("span")?.unwrap_or(1).clamp(1, 12),
            note: options.get("note")?,
            shape,
        })
    }

    /// The views of a section or tab, which is titled first and lists its views after.
    fn children(&self, options: &Table, key: &str) -> Result<Vec<View>> {
        self.list(options, key, 1)
    }

    fn chart(&self, options: &Table) -> Result<Chart> {
        let name = options.get::<String>("mark")?;
        let mark = match name.as_str() {
            "bar" => Mark::Bar,
            "line" => Mark::Line,
            "area" => Mark::Area,
            "point" => Mark::Point,
            "heatmap" => Mark::Heatmap,
            "pie" => Mark::Pie,
            "histogram" => Mark::Histogram,
            "box" => Mark::Box,
            "funnel" => Mark::Funnel,
            "waterfall" => Mark::Waterfall,
            "combo" => Mark::Combo,
            "map" => Mark::Map,
            other => bail!("there is no chart.{other}"),
        };
        let x = options.get::<Option<String>>("x")?;
        let y = options.get::<Option<String>>("y")?;
        let color = options.get::<Option<String>>("color")?;
        let example = format!("chart.{name} {{ x = \"country\", y = \"revenue\" }}");
        match mark {
            Mark::Histogram if x.is_none() => {
                bail!("a histogram counts the numbers of a column, as in chart.histogram {{ x = \"amount\" }}")
            }
            Mark::Box if y.is_none() => bail!(
                "a box plot spreads the numbers of a column, as in chart.box {{ x = \"region\", y = \"amount\" }}"
            ),
            Mark::Heatmap if color.is_none() => {
                bail!("a heatmap shades its cells by a column, as in chart.heatmap {{ x = \"month\", y = \"country\", color = \"revenue\" }}")
            }
            Mark::Map => {
                let points =
                    options.get::<Option<String>>("lat")?.is_some() && options.get::<Option<String>>("lon")?.is_some();
                if !points && (options.get::<Option<String>>("key")?.is_none() || color.is_none()) {
                    bail!("a map shades countries, as in chart.map {{ key = \"country\", color = \"revenue\" }}, or places points, as in chart.map {{ lat = \"lat\", lon = \"lon\" }}");
                }
            }
            Mark::Histogram | Mark::Box => {}
            _ if x.is_none() || y.is_none() => bail!("a chart names its x and y columns, as in {example}"),
            _ => {}
        }
        let combo_line = options.get::<Option<String>>("line")?;
        if mark == Mark::Combo && combo_line.is_none() {
            bail!("a combo chart names the column of its line, as in chart.combo {{ x = \"month\", y = \"revenue\", line = \"target\" }}");
        }
        let pick = options.get::<Option<String>>("pick")?;
        if let Some(pick) = &pick {
            self.param(pick)
                .with_context(|| format!("a chart picks a param of the report, and there is no param {pick:?}"))?;
        }
        let brush = match options.get::<Value>("brush")? {
            Value::Nil => None,
            Value::String(name) => {
                let name = name.to_str()?.to_string();
                let table = self.param(&name).with_context(|| {
                    format!("a chart brushes a param of the report, and there is no param {name:?}")
                })?;
                if table.get::<Option<mlua::Function>>("brush")?.is_none() {
                    bail!("param {name:?} cannot be set by dragging; a chart brushes a param.daterange or param.range");
                }
                Some(name)
            }
            _ => bail!("a chart brushes one param, as in brush = \"when\", of param.daterange or param.range"),
        };
        let mut rules = Vec::new();
        if let Some(list) = options.get::<Option<Table>>("rules")? {
            for rule in list.sequence_values::<Table>() {
                let rule = rule?;
                let (axis, value) = match (rule.get::<Value>("y")?, rule.get::<Value>("x")?) {
                    (Value::Nil, Value::Nil) => {
                        bail!("a rule is at a value of x or y, as in rules = {{ {{ y = 1000, label = \"Target\" }} }}")
                    }
                    (Value::Nil, x) => ("x", json(&x)?),
                    (y, _) => ("y", json(&y)?),
                };
                rules.push(Rule {
                    axis,
                    value,
                    label: rule.get("label")?,
                });
            }
        }
        let stack = options.get::<Value>("stack")?;
        let stack = match stack {
            Value::Nil => None,
            Value::Boolean(false) => Some("none".to_string()),
            Value::Boolean(true) => Some("zero".to_string()),
            Value::String(how) => {
                let how = how.to_str()?.to_string();
                if !matches!(how.as_str(), "zero" | "normalize" | "none") {
                    bail!("a chart stacks \"zero\", \"normalize\" or \"none\", not {how:?}");
                }
                Some(how)
            }
            other => bail!("stack is text, not {}", other.type_name()),
        };
        let total = match options.get::<Value>("total")? {
            Value::Nil | Value::Boolean(false) => None,
            Value::Boolean(true) => Some("Total".to_string()),
            value => Some(value.to_string()?),
        };
        Ok(Chart {
            from: self.from(options)?,
            mark,
            x,
            y,
            color,
            size: options.get("size")?,
            facet: options.get("facet")?,
            height: options.get("height")?,
            pick,
            brush,
            stack,
            rules,
            trend: options.get::<bool>("trend")?,
            bins: options.get("bins")?,
            donut: options.get::<bool>("donut")?,
            line: combo_line,
            key: options.get("key")?,
            lat: options.get("lat")?,
            lon: options.get("lon")?,
            total,
            link: options.get("link")?,
            detail: self.detail(options)?,
        })
    }

    fn pivot(&self, options: &Table) -> Result<Pivot> {
        let rows = list(options, "rows")?.unwrap_or_default();
        let columns = list(options, "columns")?.unwrap_or_default();
        let mut values = Vec::new();
        let example = "crosstab { rows = { \"region\" }, values = { revenue = \"sum\", orders = \"count\" } }";
        let given = options
            .get::<Option<Table>>("values")?
            .ok_or_else(|| anyhow!("a pivot adds up values, as in {example}"))?;
        for pair in given.pairs::<Value, Value>() {
            let (key, value) = pair?;
            let (column, how) = match (key, value) {
                (Value::String(column), Value::String(how)) => {
                    (column.to_str()?.to_string(), how.to_str()?.to_string())
                }
                (Value::Integer(_), Value::String(column)) => (column.to_str()?.to_string(), "sum".to_string()),
                _ => bail!("a pivot's values are how to add up each column, as in {example}"),
            };
            let how = match how.as_str() {
                "sum" => How::Sum,
                "avg" | "mean" => How::Avg,
                "count" => How::Count,
                "min" => How::Min,
                "max" => How::Max,
                other => bail!("a pivot cannot {other} {column:?}; it can sum, avg, count, min or max"),
            };
            values.push((column, how));
        }
        if values.is_empty() {
            bail!("a pivot adds up values, as in {example}");
        }
        if rows.len() > 8 || columns.len() > 4 {
            bail!("a pivot has at most 8 levels of rows and 4 of columns");
        }
        Ok(Pivot {
            from: self.from(options)?,
            open: options.get::<Option<usize>>("open")?.unwrap_or(1),
            rows,
            columns,
            values,
            totals: options.get::<Option<bool>>("totals")?.unwrap_or(true),
            heat: options.get::<bool>("heat")?,
        })
    }

    fn param(&self, name: &str) -> Result<&Table> {
        self.tables
            .iter()
            .find(|table| table.get::<String>(1).ok().as_deref() == Some(name))
            .ok_or_else(|| anyhow!("there is no param {name:?}"))
    }

    /// The dataset that a view's `from` names, which a report of one dataset need not.
    fn from(&self, options: &Table) -> Result<String> {
        let names: Vec<&str> = self.datasets.iter().map(|dataset| dataset.name.as_str()).collect();
        match options.get::<Option<String>>("from")? {
            Some(name) if names.contains(&name.as_str()) => Ok(name),
            Some(name) => bail!("there is no data {name:?}, only {}", names.join(", ")),
            None if names.len() == 1 => Ok(names[0].to_string()),
            None if names.is_empty() => bail!("a view shows data, and the report has none"),
            None => bail!(
                "a view of a report with several datasets names one, as in from = {:?}",
                names[0]
            ),
        }
    }

    fn detail(&self, options: &Table) -> Result<Option<String>> {
        let Some(name) = options.get::<Option<String>>("detail")? else {
            return Ok(None);
        };
        if !self.datasets.iter().any(|dataset| dataset.name == name) {
            bail!("a view's detail is a dataset of the report, and there is no data {name:?}");
        }
        Ok(Some(name))
    }
}

fn join(key: &str, place: usize) -> String {
    match key.is_empty() {
        true => place.to_string(),
        false => format!("{key}.{place}"),
    }
}

fn column(options: &Table, key: &str, example: &str) -> Result<String> {
    options
        .get::<Option<String>>(key)?
        .ok_or_else(|| anyhow!("a view names its {key} column, as in {example}"))
}

fn list(options: &Table, key: &str) -> Result<Option<Vec<String>>> {
    match options.get::<Value>(key)? {
        Value::Nil => Ok(None),
        Value::String(name) => Ok(Some(vec![name.to_str()?.to_string()])),
        Value::Table(table) => {
            let mut items = Vec::new();
            for item in table.sequence_values::<String>() {
                items.push(item.with_context(|| format!("{key} is a list of names"))?);
            }
            Ok(Some(items))
        }
        other => bail!("{key} is a list of names, not {}", other.type_name()),
    }
}
