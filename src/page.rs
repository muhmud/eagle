//! The HTML of eagle's pages. A report's page has a form of its params and its results.
//! A change to a param has htmx ask for the results alone, and put them in place.
//!
//!   results   the views of a report run, which `report()` renders whole for a first
//!             visit and `results()` alone for htmx
//!   card      the box a chart, grid or stat is drawn in; a row lays cards side by side
//!   spec      a Vega-Lite spec, which eagle.js draws a chart from, given in the
//!             chart's `data-spec`
//!
//! NOTE: eagle.js reads the `data-` attributes written here: `data-spec`, `data-pick`
//! and `data-brush` of a chart, `data-default` of a param and `data-value` of a cell.

use maud::{html, Markup, PreEscaped, DOCTYPE};
use serde_json::{json, Map, Value as Json};

use crate::format::Format;
use crate::report::{Chart, Grid, Kind, Mark, Param, Ran, Report, Rows, Shape, Stat, View, SHOWN};

/// The scripts a page loads. NOTE: from a CDN, so the browser needs the internet.
const SCRIPTS: [&str; 4] = [
    "https://cdn.jsdelivr.net/npm/htmx.org@2.0.4/dist/htmx.min.js",
    "https://cdn.jsdelivr.net/npm/vega@6",
    "https://cdn.jsdelivr.net/npm/vega-lite@6",
    "https://cdn.jsdelivr.net/npm/vega-embed@7",
];

/// How a stat writes a number whose column has no format.
const STAT: &str = ",.2~f";

/// How a stat writes a change whose column has no format.
const CHANGE: &str = ".1%";

fn page(title: &str, body: Markup) -> String {
    html! {
        (DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) " · eagle" }
                link rel="stylesheet" href="/assets/eagle.css";
                @for script in SCRIPTS { script src=(script) {} }
                script src="/assets/eagle.js" {}
            }
            body { main { (body) } }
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
            ul.reports {
                @for (name, title) in reports {
                    li.card {
                        @match title {
                            Ok(title) => a href={ "/r/" (name) } { (title) },
                            Err(error) => { (name) div.error { (error) } },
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
            a.back href="/" { "← Reports" }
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
            a.back href="/" { "← Reports" }
            h1 { (title) }
            div.error { (error) }
        },
    )
}

fn form(report: &Report) -> Markup {
    let path = format!("/r/{}", report.name);
    html! {
        form.params hx-get=(path) hx-target="#results" hx-trigger="change, submit" hx-push-url="true" hx-sync="this:replace" {
            @for param in &report.params { (input(param)) }
            @if !report.params.is_empty() {
                noscript { button { "Run" } }
                button.reset type="button" title="Set every param back to its default" { "Reset" }
            }
        }
    }
}

fn input(param: &Param) -> Markup {
    let default = param.default.as_str();
    html! {
        label {
            (param.label)
            @match param.kind {
                Kind::Choice => select name=(param.name) data-default=(default) {
                    option value="" selected[param.text.is_empty()] { "All" }
                    @for choice in &param.options {
                        option value=(choice) selected[*choice == param.text] { (choice) }
                    }
                },
                Kind::Number => input type="number" step="any" name=(param.name) value=(param.text) data-default=(default);,
                Kind::Date => input type="date" name=(param.name) value=(param.text) data-default=(default);,
                Kind::Text => input type="text" name=(param.name) value=(param.text) data-default=(default);,
            }
        }
    }
}

/// The views of a report run. `query` is the query string that ran it, for the links
/// to download its data.
pub fn results(ran: &Ran, query: &str) -> String {
    let data = match &ran.data {
        Ok(data) => data,
        Err(error) => return html! { div.error { (error) } }.into_string(),
    };
    let report = &ran.report;
    let download = |dataset: &str, extension: &str| format!("/r/{}/{dataset}.{extension}?{query}", report.name);
    html! {
        @for view in &report.views { (self::view(ran, view)) }
        p.note {
            "Download: "
            @for (number, (dataset, rows)) in data.iter().enumerate() {
                @if number > 0 { " · " }
                (dataset) " ("
                a href=(download(dataset, "csv")) { "CSV" } ", "
                a href=(download(dataset, "json")) { "JSON" } ", "
                a href=(download(dataset, "parquet")) { "Parquet" } ")"
                @if rows.as_ref().is_ok_and(|rows| rows.cut) { ", of which the page shows " (SHOWN) " rows" }
            }
        }
    }
    .into_string()
}

fn view(ran: &Ran, view: &View) -> Markup {
    let report = &ran.report;
    let title = view.title.as_deref();
    match &view.shape {
        Shape::Row(views) => {
            let columns = views
                .iter()
                .map(|view| format!("{}fr", view.span))
                .collect::<Vec<_>>()
                .join(" ");
            html! {
                div.row style={ "grid-template-columns: " (columns) } {
                    @for child in views { (self::view(ran, child)) }
                }
            }
        }
        Shape::Chart(chart) => {
            let hint = match (&chart.pick, &chart.brush) {
                (Some(_), _) => Some("Click to filter by it"),
                (None, Some(_)) => Some("Drag across to zoom, double-click to reset"),
                (None, None) => None,
            };
            html! {
                section.card {
                    @if title.is_some() || hint.is_some() {
                        h2 { (title.unwrap_or_default()) @if let Some(hint) = hint { span.hint { (hint) } } }
                    }
                    @match rows(ran, &chart.from) {
                        Err(error) => div.error { (error) },
                        Ok(rows) if rows.rows.is_empty() => p.note { "No rows." },
                        Ok(rows) => div.chart
                            data-spec=(self::chart(report, chart, rows))
                            data-pick=[chart.pick.as_deref()]
                            data-brush=[chart.brush.as_ref().map(|(first, last)| format!("{first},{last}"))] {},
                    }
                }
            }
        }
        Shape::Grid(grid) => html! {
            section.card {
                @if let Some(title) = title { h2 { (title) } }
                @match rows(ran, &grid.from) {
                    Err(error) => div.error { (error) },
                    Ok(rows) => (self::grid(report, grid, rows)),
                }
            }
        },
        Shape::Stat(stat) => self::stat(ran, stat, title),
    }
}

fn rows<'a>(ran: &'a Ran, dataset: &str) -> Result<&'a Rows, String> {
    match ran.rows(dataset) {
        Some(Ok(rows)) => Ok(rows),
        Some(Err(error)) => Err(error.clone()),
        None => Err(format!("there is no data {dataset:?}")),
    }
}

/// What Vega-Lite is told a column holds, from its first value that is not null.
#[derive(Clone, Copy, PartialEq)]
enum Measure {
    Quantitative,
    Temporal,
    Nominal,
}

/// A column that a chart encodes.
struct Field<'a> {
    name: &'a str,
    measure: Measure,
    title: String,
    format: Option<&'a Format>,
}

impl<'a> Field<'a> {
    fn new(report: &'a Report, rows: &Rows, name: &'a str) -> Field<'a> {
        let measure = match first(rows, name) {
            Some(Json::Number(_)) => Measure::Quantitative,
            Some(Json::String(text)) if dated(text) => Measure::Temporal,
            _ => Measure::Nominal,
        };
        Field {
            name,
            measure,
            title: report.label(name),
            format: report.format(name),
        }
    }

    /// The encoding of the field. A date is read in UTC, as its text names a day and not
    /// a moment. A category keeps the order of the rows, which its dataset may have sorted,
    /// and has no title, as its values and the card's title name it.
    fn encode(&self) -> Map<String, Json> {
        let mut encoding = Map::new();
        encoding.insert("field".into(), json!(field(self.name)));
        let measure = match self.measure {
            Measure::Quantitative => "quantitative",
            Measure::Temporal => "temporal",
            Measure::Nominal => "nominal",
        };
        encoding.insert("type".into(), json!(measure));
        encoding.insert("title".into(), json!(self.title));
        match self.measure {
            Measure::Temporal => {
                encoding.insert("timeUnit".into(), json!("utcyearmonthdate"));
            }
            Measure::Nominal => {
                encoding.insert("sort".into(), Json::Null);
                encoding.insert("title".into(), Json::Null);
            }
            Measure::Quantitative => {}
        }
        encoding
    }

    fn axis(&self) -> Json {
        let mut encoding = self.encode();
        if let (Measure::Quantitative, Some(format)) = (self.measure, self.format) {
            encoding.insert("axis".into(), json!({ "format": format.pattern }));
        }
        Json::Object(encoding)
    }

    /// The encoding of the field as a chart's colour. A category takes its colours in the
    /// order of `domain`, if given, so that each keeps its colour when others are filtered
    /// out.
    fn legend(&self, domain: Option<&[String]>) -> Json {
        let mut encoding = self.encode();
        match (self.measure, self.format) {
            (Measure::Quantitative, Some(format)) => {
                encoding.insert("legend".into(), json!({ "format": format.pattern }));
            }
            (Measure::Quantitative, None) => {}
            _ => {
                encoding.insert("legend".into(), json!({ "title": null }));
                if let Some(domain) = domain {
                    encoding.insert("scale".into(), json!({ "domain": domain }));
                }
            }
        }
        Json::Object(encoding)
    }

    fn tip(&self) -> Json {
        let mut encoding = self.encode();
        encoding.remove("sort");
        encoding.insert("title".into(), json!(self.title));
        match (self.measure, self.format) {
            (Measure::Quantitative, Some(format)) => {
                encoding.insert("format".into(), json!(format.pattern));
            }
            (Measure::Temporal, _) => {
                encoding.insert("format".into(), json!("%a %b %-d, %Y"));
            }
            _ => {}
        }
        Json::Object(encoding)
    }
}

/// The Vega-Lite spec of a chart of `rows`. A line or area has a rule that follows the
/// pointer, whose tooltip has every series at that `x`. A chart that picks, or whose
/// series are a param's values, shows the param's value bright and the rest faint while
/// the param is set; one with a legend of series does the same for a series clicked in
/// the legend. A `color` column named as a choice param has its colours in the order of
/// the param's options.
fn chart(report: &Report, chart: &Chart, rows: &Rows) -> String {
    let x = Field::new(report, rows, &chart.x);
    let y = Field::new(report, rows, &chart.y);
    let color = chart.color.as_deref().map(|name| Field::new(report, rows, name));
    let horizontal = x.measure == Measure::Quantitative && y.measure == Measure::Nominal;
    let mut encoding = Map::new();
    encoding.insert("x".into(), x.axis());
    encoding.insert("y".into(), y.axis());
    let domain = color
        .as_ref()
        .and_then(|color| report.param(color.name))
        .filter(|param| param.kind == Kind::Choice && !param.options.is_empty())
        .map(|param| param.options.as_slice());
    let mut tips = vec![x.tip(), y.tip()];
    if let Some(color) = &color {
        encoding.insert("color".into(), color.legend(domain));
        tips.push(color.tip());
    }
    encoding.insert("tooltip".into(), Json::Array(tips));
    let mut params = Vec::new();
    let series = chart.color.as_deref().filter(|_| chart.mark != Mark::Heatmap);
    let picked = chart
        .pick
        .as_deref()
        .or(series)
        .and_then(|name| report.param(name))
        .filter(|param| !param.text.is_empty());
    if let Some(param) = picked {
        let test = format!("datum[{}] == {}", json!(param.name), json!(param.text));
        encoding.insert(
            "opacity".into(),
            json!({ "condition": { "test": test, "value": 1 }, "value": 0.3 }),
        );
    } else if let Some(color) = color.as_ref().filter(|_| chart.mark != Mark::Heatmap) {
        params.push(
            json!({ "name": "focus", "select": { "type": "point", "fields": [field(color.name)] }, "bind": "legend" }),
        );
        encoding.insert(
            "opacity".into(),
            json!({ "condition": { "param": "focus", "value": 1 }, "value": 0.2 }),
        );
    }
    if chart.brush.is_some() {
        params.push(json!({ "name": "brush", "select": { "type": "interval", "encodings": ["x"] } }));
    }
    let mut mark = match chart.mark {
        Mark::Bar => {
            let mut mark = json!({ "type": "bar" });
            mark[if horizontal { "height" } else { "width" }] = json!({ "band": 0.7 });
            if color.is_none() {
                mark["cornerRadiusEnd"] = json!(4);
            }
            mark
        }
        Mark::Line => json!({ "type": "line", "interpolate": "monotone" }),
        Mark::Area => json!({ "type": "area", "interpolate": "monotone", "line": true, "fillOpacity": 0.3 }),
        Mark::Point => json!({ "type": "point", "filled": true, "size": 70 }),
        Mark::Heatmap => json!({ "type": "rect" }),
    };
    if chart.pick.is_some() {
        mark["cursor"] = json!("pointer");
    }
    let height = match (y.measure, chart.height) {
        (_, Some(height)) => json!(height),
        (Measure::Nominal, None) => json!({ "step": if chart.mark == Mark::Heatmap { 30 } else { 28 } }),
        _ => json!(260),
    };
    let mut drawn = json!({ "mark": mark, "encoding": encoding });
    if !params.is_empty() {
        drawn["params"] = Json::Array(params);
    }
    let mut spec = json!({
        "$schema": "https://vega.github.io/schema/vega-lite/v6.json",
        "width": "container",
        "height": height,
        "autosize": { "type": "fit-x", "contains": "padding" },
        "data": { "values": rows.rows },
    });
    if matches!(chart.mark, Mark::Line | Mark::Area) && x.measure != Measure::Nominal {
        spec["layer"] = json!([drawn, hover(&x, &y, color.as_ref(), domain, rows)]);
    } else if let (Json::Object(spec), Json::Object(drawn)) = (&mut spec, drawn) {
        spec.extend(drawn);
    }
    spec.to_string()
}

/// A rule at the `x` nearest the pointer, whose tooltip has the `y` of each series there,
/// in the order of `domain` if given.
fn hover(x: &Field, y: &Field, color: Option<&Field>, domain: Option<&[String]>, rows: &Rows) -> Json {
    let mut tips = vec![x.tip()];
    let mut transform = Vec::new();
    match color {
        Some(color) => {
            transform.push(json!({ "pivot": field(color.name), "value": field(y.name), "groupby": [field(x.name)] }));
            let mut series: Vec<String> = Vec::new();
            for row in &rows.rows {
                if let Some(name) = row.get(color.name).filter(|name| !name.is_null()) {
                    let name = text(name);
                    if !series.contains(&name) {
                        series.push(name);
                    }
                }
            }
            if let Some(domain) = domain {
                series.sort_by_key(|name| domain.iter().position(|known| known == name).unwrap_or(domain.len()));
            }
            for name in series {
                let mut tip = json!({ "field": field(&name), "type": "quantitative", "title": name });
                if let Some(format) = y.format {
                    tip["format"] = json!(format.pattern);
                }
                tips.push(tip);
            }
        }
        None => tips.push(y.tip()),
    }
    json!({
        "transform": transform,
        "mark": { "type": "rule", "strokeWidth": 1 },
        "encoding": {
            "x": x.axis(),
            "opacity": { "condition": { "param": "hover", "empty": false, "value": 0.7 }, "value": 0 },
            "tooltip": tips,
        },
        "params": [{
            "name": "hover",
            "select": { "type": "point", "fields": [field(x.name)], "nearest": true, "on": "pointerover", "clear": "pointerout" },
        }],
    })
}

/// A stat's card: its label, its number, the change in it and a line of its trend.
fn stat(ran: &Ran, stat: &Stat, title: Option<&str>) -> Markup {
    let report = &ran.report;
    let label = stat
        .label
        .clone()
        .or(title.map(str::to_string))
        .unwrap_or_else(|| report.label(&stat.value));
    let body = match rows(ran, &stat.from) {
        Err(error) => html! { div.error { (error) } },
        Ok(rows) => {
            let row = rows.rows.first();
            let value = row.and_then(|row| row.get(&stat.value)).unwrap_or(&Json::Null);
            let change = stat
                .change
                .as_deref()
                .and_then(|column| Some((column, row?.get(column)?.as_f64()?)));
            html! {
                div.value { (number(report, &stat.value, value, STAT)) }
                @if let Some((column, change)) = change {
                    @let format = report.format(column).cloned().unwrap_or_else(|| Format::parse(CHANGE).expect("CHANGE is a format"));
                    @let (class, arrow) = if change > 0.0 { ("change up", "▲ ") } else if change < 0.0 { ("change down", "▼ ") } else { ("change", "") };
                    div class=(class) {
                        (arrow) (format.write(change.abs()))
                        @if let Some(against) = &stat.against { span.against { " " (against) } }
                    }
                }
                @if let Some(trend) = &stat.trend {
                    @match rows_of(ran, &trend.from) {
                        Some(rows) => div.spark.chart data-spec=(spark(report, &trend.x, &trend.y, rows)) {},
                        None => {},
                    }
                }
            }
        }
    };
    html! {
        section.card.stat {
            div.label { (label) }
            (body)
        }
    }
}

fn rows_of<'a>(ran: &'a Ran, dataset: &str) -> Option<&'a Rows> {
    ran.rows(dataset)?.as_ref().ok().filter(|rows| !rows.rows.is_empty())
}

/// A small line of `y` over `x`, with no axes.
fn spark(report: &Report, x: &str, y: &str, rows: &Rows) -> String {
    let x = Field::new(report, rows, x);
    let y = Field::new(report, rows, y);
    let mut along = x.encode();
    along.insert("axis".into(), Json::Null);
    json!({
        "$schema": "https://vega.github.io/schema/vega-lite/v6.json",
        "width": "container",
        "height": 40,
        "padding": 0,
        "autosize": { "type": "fit-x", "contains": "padding" },
        "data": { "values": rows.rows },
        "encoding": {
            "x": along,
            "y": { "field": field(y.name), "type": "quantitative", "axis": null, "scale": { "zero": false } },
        },
        "layer": [
            { "mark": { "type": "area", "interpolate": "monotone", "fillOpacity": 0.12 } },
            {
                "mark": { "type": "line", "interpolate": "monotone", "strokeWidth": 1.5 },
                "encoding": { "tooltip": [x.tip(), y.tip()] },
            },
        ],
    })
    .to_string()
}

fn grid(report: &Report, grid: &Grid, rows: &Rows) -> Markup {
    let columns = grid.columns.as_ref().unwrap_or(&rows.columns);
    let numeric = |column: &String| matches!(first(rows, column), Some(Json::Number(_)));
    let largest = |column: &String| {
        rows.rows
            .iter()
            .filter_map(|row| row.get(column)?.as_f64())
            .fold(0.0, |largest: f64, value| largest.max(value.abs()))
    };
    let bars: Vec<(&String, f64)> = grid
        .bars
        .iter()
        .filter(|column| numeric(column))
        .map(|column| (column, largest(column)))
        .collect();
    html! {
        div.scroll {
            table.grid {
                thead { tr { @for column in columns { th class=[numeric(column).then_some("number")] { (report.label(column)) } } } }
                tbody {
                    @for row in &rows.rows {
                        tr {
                            @for column in columns {
                                @let value = row.get(column).unwrap_or(&Json::Null);
                                @let bar = bars.iter().find(|(name, _)| *name == column).map(|(_, largest)| *largest);
                                @match value.as_f64() {
                                    Some(number) => {
                                        @let share = bar.filter(|largest| *largest > 0.0).map(|largest| format!("--share: {:.4}", number.abs() / largest));
                                        td.number data-value=(number) {
                                            @match share {
                                                Some(share) => div.bar { span.track { i style=(share) {} } span { (self::number(report, column, value, "")) } },
                                                None => (self::number(report, column, value, "")),
                                            }
                                        }
                                    },
                                    None => td { (text(value)) },
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// `value` of `column`, written by the column's format, or by `fallback` if it has none
/// and `fallback` is a format.
fn number(report: &Report, column: &str, value: &Json, fallback: &str) -> String {
    let Some(number) = value.as_f64() else {
        return match value {
            Json::Null => "–".to_string(),
            value => text(value),
        };
    };
    let fallback = Format::parse(fallback).ok().filter(|_| !fallback.is_empty());
    match report.format(column).or(fallback.as_ref()) {
        Some(format) => format.write(number),
        None => text(value),
    }
}

fn text(value: &Json) -> String {
    match value {
        Json::Null => String::new(),
        Json::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn first<'a>(rows: &'a Rows, column: &str) -> Option<&'a Json> {
    rows.rows
        .iter()
        .filter_map(|row| row.get(column))
        .find(|value| !value.is_null())
}

/// `name` as a Vega-Lite field, in which `.` and brackets would reach into an object.
fn field(name: &str) -> String {
    let mut escaped = String::new();
    for c in name.chars() {
        if matches!(c, '.' | '[' | ']' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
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
