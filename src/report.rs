//! Runs a report file in a worker and gives what a page shows of it.
//!
//!   spec     the table a report file returns from `report { ... }`; see `prelude.lua`
//!   query    the params of a request as text, by name, e.g. `least=5`
//!   rows     what the report's `data` gives for the query, as JSON objects
//!
//! NOTE: each run reads the file again, so a report changes as soon as its file does.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use hawk::script::Program;
use mlua::{Function, Table, Value};
use serde_json::{Map, Value as Json};

use crate::pool::Worker;

/// The most rows a page shows. A report that gives more says that it was cut.
pub const SHOWN: u64 = 1000;

/// A param, with its text in the query, or its default.
pub struct Param {
    pub name: String,
    pub label: String,
    pub kind: Kind,
    pub text: String,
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

pub enum View {
    Chart {
        mark: String,
        x: String,
        y: String,
        color: Option<String>,
        title: Option<String>,
    },
    Grid {
        title: Option<String>,
    },
}

pub struct Report {
    pub name: String,
    pub title: String,
    pub params: Vec<Param>,
    pub views: Vec<View>,
}

/// A report run for a query. `rows` is an error, with what the reader is told, if `data`
/// failed, so the page still shows the params to change.
pub struct Ran {
    pub report: Report,
    pub rows: Result<Rows, String>,
}

pub struct Rows {
    /// Each name that a row has, in the order first seen.
    pub columns: Vec<String>,
    pub rows: Vec<Map<String, Json>>,
    /// Whether `data` gave more than `SHOWN` rows.
    pub cut: bool,
}

/// The file of the report `name` in `dir`. A name has only letters, digits, `_` and `-`,
/// so that one from a URL cannot reach outside `dir`.
pub fn file(dir: &Path, name: &str) -> Result<PathBuf> {
    let named = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !named {
        bail!("no report is called {name:?}");
    }
    let path = dir.join(format!("{name}.lua"));
    if !path.is_file() {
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

/// The report at `path`, without running its `data`.
pub fn describe(worker: &Worker, name: &str, path: &Path) -> Result<Report> {
    let (report, _) = load(worker, name, path, &[])?;
    Ok(report)
}

/// The report at `path`, run for `query`.
pub fn run(worker: &Worker, name: &str, path: &Path, query: &[(String, String)]) -> Result<Ran> {
    let (report, spec) = load(worker, name, path, query)?;
    let rows = data(worker, &report, &spec, None).map_err(|error| hawk::script::message(&error));
    Ok(Ran { report, rows })
}

/// The rows of the report at `path`, run for `query`, all of them, in `format`.
pub fn export(
    worker: &Worker,
    name: &str,
    path: &Path,
    query: &[(String, String)],
    format: hawk::format::Format,
) -> Result<Vec<u8>> {
    let (report, spec) = load(worker, name, path, query)?;
    let body = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    data(worker, &report, &spec, Some((body.clone(), format)))?;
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
    let mut views = Vec::new();
    if let Some(list) = spec.get::<Option<Table>>("view")? {
        for options in list.sequence_values::<Table>() {
            views.push(view(&options?)?);
        }
    }
    let report = Report {
        name: name.to_string(),
        title,
        params,
        views,
    };
    Ok((report, spec))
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
    let text = match query.iter().rev().find(|(given, _)| *given == name) {
        Some((_, text)) => text.clone(),
        None => match options.get::<Value>("default")? {
            Value::Nil => String::new(),
            default => default.to_string()?,
        },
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
        options: choices,
    })
}

fn view(options: &Table) -> Result<View> {
    let title = options.get::<Option<String>>("title")?;
    Ok(match options.get::<String>("view")?.as_str() {
        "chart" => {
            let field = |key: &str| -> Result<String> {
                options.get::<Option<String>>(key)?.ok_or_else(|| {
                    anyhow!("a chart names its {key} column, as in chart.bar {{ x = \"day\", y = \"n\" }}")
                })
            };
            View::Chart {
                mark: options.get("mark")?,
                x: field("x")?,
                y: field("y")?,
                color: options.get("color")?,
                title,
            }
        }
        "grid" => View::Grid { title },
        other => bail!("there is no view {other:?}"),
    })
}

/// Calls the report's `data` with its params, and gives the first `SHOWN` rows, or writes
/// every row to `export` in its format and gives no rows.
fn data(
    worker: &Worker,
    report: &Report,
    spec: &Table,
    export: Option<(std::sync::Arc<std::sync::Mutex<Vec<u8>>>, hawk::format::Format)>,
) -> Result<Rows> {
    let lua = worker.engine.lua();
    let params = lua.create_table()?;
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
    let function: Function = spec
        .get::<Option<Function>>("data")?
        .ok_or_else(|| anyhow!("a report has data = function(params) ... end"))?;
    let returned: Value = function.call(params)?;
    let stream = worker
        .engine
        .stream(&returned)?
        .ok_or_else(|| anyhow!("data gives a stream, not {}", returned.type_name()))?;
    if let Some((body, format)) = export {
        let look = hawk::format::Look {
            array: true,
            pretty: Some(false),
            header: Some(true),
            ..Default::default()
        };
        stream.write_to(hawk::io::Shared(body), format, look)?;
        return Ok(Rows {
            columns: Vec::new(),
            rows: Vec::new(),
            cut: false,
        });
    }
    let mut rows = Vec::new();
    let mut columns: Vec<String> = Vec::new();
    for row in stream.head(SHOWN + 1).collect()? {
        let Json::Object(row) = serde_json::from_str::<Json>(&row.text())? else {
            bail!("data gives rows of named columns");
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
