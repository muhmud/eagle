//! The HTML of eagle's pages. A report's page has a form of its params and its results.
//! A change to a param has htmx ask for the results alone, and put them in place.
//!
//!   results   the views of a report run, which `report()` renders whole for a first
//!             visit and `results()` alone for htmx
//!   spec      a Vega-Lite spec, which the browser draws a chart from

use maud::{html, Markup, PreEscaped, DOCTYPE};
use serde_json::{json, Map, Value as Json};

use crate::report::{Kind, Param, Ran, Report, Rows, View, SHOWN};

/// The scripts a page loads. NOTE: from a CDN, so the browser needs the internet.
const SCRIPTS: [&str; 4] = [
    "https://cdn.jsdelivr.net/npm/htmx.org@2.0.4/dist/htmx.min.js",
    "https://cdn.jsdelivr.net/npm/vega@6",
    "https://cdn.jsdelivr.net/npm/vega-lite@6",
    "https://cdn.jsdelivr.net/npm/vega-embed@7",
];

const STYLE: &str = r#"
body { font-family: system-ui, sans-serif; margin: 2rem auto; max-width: 72rem; padding: 0 1rem; color: #1d2433; }
a { color: #2f5fd0; }
h1 { margin-bottom: .25rem; }
form.params { display: flex; gap: 1rem; flex-wrap: wrap; align-items: end; margin: 1rem 0 1.5rem; }
form.params label { display: flex; flex-direction: column; font-size: .85rem; gap: .25rem; }
form.params input, form.params select { font: inherit; padding: .3rem .4rem; }
section { margin-bottom: 2rem; }
table { border-collapse: collapse; font-size: .9rem; }
th, td { padding: .3rem .75rem; border-bottom: 1px solid #e3e6ec; text-align: left; }
td.number { text-align: right; font-variant-numeric: tabular-nums; }
.error { color: #b42318; background: #fef3f2; padding: .75rem 1rem; border-radius: .25rem; white-space: pre-wrap; }
.note { color: #667085; font-size: .85rem; }
.htmx-request #results { opacity: .5; }
"#;

fn page(title: &str, body: Markup) -> String {
    html! {
        (DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                title { (title) " · eagle" }
                @for script in SCRIPTS { script src=(script) {} }
                style { (PreEscaped(STYLE)) }
            }
            body { (body) }
        }
    }
    .into_string()
}

/// The list of reports, each with its title, or why it could not be read.
pub fn index(reports: &[(String, Result<String, String>)]) -> String {
    page(
        "Reports",
        html! {
            h1 { "Reports" }
            ul {
                @for (name, title) in reports {
                    li {
                        @match title {
                            Ok(title) => a href={ "/r/" (name) } { (title) },
                            Err(error) => { (name) " " span.error { (error) } },
                        }
                    }
                }
            }
        },
    )
}

/// A report's page whole.
pub fn report(ran: &Ran, query: &str) -> String {
    let report = &ran.report;
    page(
        &report.title,
        html! {
            p { a href="/" { "← Reports" } }
            h1 { (report.title) }
            (form(report))
            div #results { (PreEscaped(results(ran, query))) }
        },
    )
}

/// A page that says why a report could not be shown.
pub fn failed(title: &str, error: &str) -> String {
    page(
        title,
        html! {
            p { a href="/" { "← Reports" } }
            h1 { (title) }
            div.error { (error) }
        },
    )
}

fn form(report: &Report) -> Markup {
    let path = format!("/r/{}", report.name);
    html! {
        form.params hx-get=(path) hx-target="#results" hx-trigger="change, submit" hx-push-url="true" {
            @for param in &report.params { (input(param)) }
            @if !report.params.is_empty() { noscript { button { "Run" } } }
        }
    }
}

fn input(param: &Param) -> Markup {
    html! {
        label {
            (param.label)
            @match param.kind {
                Kind::Choice => select name=(param.name) {
                    option value="" selected[param.text.is_empty()] { "(any)" }
                    @for choice in &param.options {
                        option value=(choice) selected[*choice == param.text] { (choice) }
                    }
                },
                Kind::Number => input type="number" step="any" name=(param.name) value=(param.text);,
                Kind::Date => input type="date" name=(param.name) value=(param.text);,
                Kind::Text => input type="text" name=(param.name) value=(param.text);,
            }
        }
    }
}

/// The views of a report run. `query` is the query string that ran it, for the
/// links to download its rows.
pub fn results(ran: &Ran, query: &str) -> String {
    let rows = match &ran.rows {
        Ok(rows) => rows,
        Err(error) => return html! { div.error { (error) } }.into_string(),
    };
    let download = |extension: &str| format!("/r/{}/data.{extension}?{query}", ran.report.name);
    html! {
        @for (number, view) in ran.report.views.iter().enumerate() {
            section {
                @match view {
                    View::Chart { title, .. } => {
                        @if let Some(title) = title { h2 { (title) } }
                        (chart(number, view, rows))
                    },
                    View::Grid { title } => {
                        @if let Some(title) = title { h2 { (title) } }
                        (grid(rows))
                    },
                }
            }
        }
        p.note {
            @if rows.cut { "Showing the first " (SHOWN) " rows. " }
            "Download: "
            a href=(download("csv")) { "CSV" } " · "
            a href=(download("json")) { "JSON" } " · "
            a href=(download("parquet")) { "Parquet" }
        }
    }
    .into_string()
}

fn grid(rows: &Rows) -> Markup {
    html! {
        table {
            thead { tr { @for column in &rows.columns { th { (column) } } } }
            tbody {
                @for row in &rows.rows {
                    tr {
                        @for column in &rows.columns {
                            @let value = row.get(column).unwrap_or(&Json::Null);
                            td class=[value.is_number().then_some("number")] { (cell(value)) }
                        }
                    }
                }
            }
        }
    }
}

fn cell(value: &Json) -> String {
    match value {
        Json::Null => String::new(),
        Json::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// A chart of `rows`, drawn by vega-embed once htmx or the page puts it in place.
fn chart(number: usize, view: &View, rows: &Rows) -> Markup {
    let View::Chart { mark, x, y, color, .. } = view else {
        unreachable!("only a chart is drawn as one");
    };
    let mut encoding = Map::new();
    encoding.insert("x".to_string(), encode(x, rows, mark == "bar"));
    encoding.insert("y".to_string(), encode(y, rows, false));
    if let Some(color) = color {
        encoding.insert("color".to_string(), encode(color, rows, false));
    }
    let spec = json!({
        "$schema": "https://vega.github.io/schema/vega-lite/v6.json",
        "width": "container",
        "height": 300,
        "data": { "values": rows.rows },
        "mark": { "type": mark, "tooltip": true },
        "encoding": encoding,
    });
    // NOTE: `</` would end the script early, so it is written as JSON's `<\/`.
    let spec = spec.to_string().replace("</", "<\\/");
    let id = format!("chart-{number}");
    html! {
        div id=(id) style="width: 100%" {}
        script { (PreEscaped(format!("vegaEmbed('#{id}', {spec}, {{ actions: false }});"))) }
    }
}

/// The encoding of the column `field`, whose type is read from its first value that is
/// not null. A bar's `x` keeps the order of the rows, which `data` may have sorted.
fn encode(field: &str, rows: &Rows, ordered: bool) -> Json {
    let first = rows
        .rows
        .iter()
        .filter_map(|row| row.get(field))
        .find(|value| !value.is_null());
    let kind = match first {
        Some(Json::Number(_)) => "quantitative",
        Some(Json::String(text)) if dated(text) => "temporal",
        _ => "nominal",
    };
    let mut encoding = json!({ "field": field, "type": kind });
    if ordered && kind == "nominal" {
        encoding["sort"] = Json::Null;
    }
    encoding
}

/// Whether `text` starts as a date does, e.g. `2026-12-23`.
fn dated(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 10
        && bytes[..10].iter().enumerate().all(|(place, byte)| match place {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}
