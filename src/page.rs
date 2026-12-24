//! The HTML of eagle's pages. A report's page has its controls and its views; a change to
//! a control has eagle.js ask for both again, and swap in those whose hash changed.
//!
//!   card      the box a chart, grid, stat or crosstab is drawn in; a row lays cards side
//!             by side, and a column stacks them
//!   hash      `data-hash` of a control or view: a hash of its HTML, which eagle.js
//!             compares to keep what has not changed, such as a chart already drawn
//!   spec      a Vega-Lite spec, which eagle.js draws a chart from, given in the
//!             chart's `data-spec`
//!   drawer    a panel over the page of the rows behind a view, or behind a row of one
//!
//! NOTE: eagle.js reads the `data-` attributes written here; its glossary lists them.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use maud::{html, Markup, PreEscaped, DOCTYPE};
use serde_json::{json, Map, Value as Json};

use crate::assets;
use crate::data::{Data, Rows};
use crate::format::Format;
use crate::pivot;
use crate::report::{encode, Chart, Grid, How, Loaded, Mark, Pivot, Report, Shape, Stat, View};

/// How a stat writes a number whose column has no format.
const STAT: &str = ",.2~f";

/// How a stat writes a change whose column has no format.
const CHANGE: &str = ".1%";

/// What every page of a server has besides its body.
#[derive(Clone, Default)]
pub struct Shell {
    /// Whether the page reloads itself when a file of the reports changes.
    pub dev: bool,
    /// The names of the widgets whose scripts each page loads.
    pub widgets: Vec<String>,
}

fn page(shell: &Shell, title: &str, body: Markup) -> String {
    html! {
        (DOCTYPE)
        html {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) " · eagle" }
                link rel="stylesheet" href=(assets::url("eagle.css"));
                @for script in assets::SCRIPTS { script src=(assets::url(script)) defer {} }
                @for widget in &shell.widgets { script src={ "/widgets/" (widget) ".js" } defer {} }
            }
            body data-dev[shell.dev] data-world=(assets::url("world-110m.json")) { main { (body) } }
        }
    }
    .into_string()
}

/// A report by its name, with its title and description, or why it could not be read.
pub type Listed = (String, Result<(String, Option<String>), String>);

/// The list of reports.
pub fn index(shell: &Shell, reports: &[Listed]) -> String {
    page(
        shell,
        "Reports",
        html! {
            h1 { "Reports" }
            ul.reports {
                @for (name, title) in reports {
                    li.card {
                        @match title {
                            Ok((title, description)) => {
                                a href={ "/r/" (name) } { (title) }
                                @if let Some(description) = description { p.note { (description) } }
                            },
                            Err(error) => { (name) div.error { (error) } },
                        }
                    }
                }
            }
        },
    )
}

/// A page that says why a report could not be shown.
pub fn failed(shell: &Shell, title: &str, error: &str) -> String {
    page(
        shell,
        title,
        html! {
            a.back href="/" { "← Reports" }
            h1 { (title) }
            div.error { (error) }
        },
    )
}

/// What a report's page is drawn from: the report, read for a query, and its data.
pub struct Drawn<'a> {
    pub loaded: &'a Loaded,
    pub data: &'a Data<'a>,
    /// The colours of a column named as a param, in the order of the param's options.
    pub domain: &'a dyn Fn(&str) -> Option<Vec<String>>,
}

impl Drawn<'_> {
    fn report(&self) -> &Report {
        &self.loaded.report
    }

    /// The query of the page's params, for the links to its data.
    fn query(&self) -> String {
        encode(&self.loaded.params.query())
    }

    /// The values of the param `name`, as its state has them.
    fn picked(&self, name: &str) -> Vec<String> {
        self.loaded
            .params
            .controls
            .iter()
            .find(|control| control.name == name && !control.hidden)
            .map(|control| control.state.values.clone())
            .unwrap_or_default()
    }

    fn url(&self, path: &str) -> String {
        let query = self.query();
        match query.is_empty() {
            true => format!("/r/{}/{path}", self.report().name),
            false => format!("/r/{}/{path}?{query}", self.report().name),
        }
    }
}

/// A report's page whole.
pub fn report(shell: &Shell, drawn: &Drawn) -> String {
    let report = drawn.report();
    let views = views(drawn);
    page(
        shell,
        &report.title,
        html! {
            header {
                a.back href="/" { "← Reports" }
                h1 { (report.title) }
                @if let Some(description) = &report.description { p.description { (description) } }
            }
            (controls(drawn))
            (views)
            dialog #drawer {
                div.head { h2 {} button.close type="button" aria-label="Close" { "×" } }
                div.body {}
            }
        },
    )
}

/// The controls and views of a report alone, which eagle.js swaps into its page.
pub fn partial(drawn: &Drawn) -> String {
    let views = views(drawn);
    html! { (controls(drawn)) (views) }.into_string()
}

fn hash(text: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

fn controls(drawn: &Drawn) -> Markup {
    let loaded = drawn.loaded;
    let report = drawn.report();
    let shown: Vec<_> = loaded
        .params
        .controls
        .iter()
        .filter(|control| !control.hidden)
        .collect();
    html! {
        form #controls .controls action={ "/r/" (report.name) } data-apply=[report.apply.then_some("button")] {
            @for control in &shown {
                @let inner = html! {
                    span.label { (control.label) }
                    input type="hidden" name=(control.name) value="";
                    (control.markup)
                    @if let Some(error) = &control.error { span.error { (error) } }
                };
                @let inner = inner.into_string();
                div.control.invalid[control.error.is_some()] data-name=(control.name) data-hash=(hash(&inner)) { (PreEscaped(inner)) }
            }
            @for (tab, title) in &loaded.params.tabs { input type="hidden" name=(tab) value=(title); }
            @if !shown.is_empty() {
                span.actions {
                    @if report.apply { button.apply type="submit" { "Apply" } }
                    noscript { button type="submit" { "Run" } }
                    button.reset type="button" title="Set every param back to its default" { "Reset" }
                }
            }
        }
    }
}

fn views(drawn: &Drawn) -> Markup {
    let report = drawn.report();
    let refresh = report.refresh.map(|every| every.as_millis().to_string());
    let body = match drawn.loaded.params.ready() {
        false => {
            let missing: Vec<&str> = drawn
                .loaded
                .params
                .controls
                .iter()
                .filter(|control| control.missing)
                .map(|control| control.label.as_str())
                .collect();
            html! { p.waiting.card { "Choose " (missing.join(", ")) " to see this report." } }
        }
        true => {
            let views: Vec<Markup> = report.views.iter().map(|view| self::view(drawn, view)).collect();
            let ran = drawn.data.ran();
            let cut: Vec<&String> = ran.iter().filter(|(_, cut)| *cut).map(|(name, _)| name).collect();
            html! {
                @for view in views { (view) }
                @if !cut.is_empty() {
                    p.note { "Some views show only the first rows of their data: " (cut.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", ")) ". Download it for every row." }
                }
            }
        }
    };
    html! { div #views data-refresh=[refresh] { (body) } }
}

/// `inner` in an element with the view's key and the hash of its HTML.
fn keyed(view: &View, class: &str, style: Option<String>, inner: Markup) -> Markup {
    let inner = inner.into_string();
    html! {
        div class=(class) style=[style] data-key=(view.key) data-hash=(hash(&inner)) { (PreEscaped(inner)) }
    }
}

fn spans(views: &[View]) -> String {
    views
        .iter()
        .map(|view| format!("{}fr", view.span))
        .collect::<Vec<_>>()
        .join(" ")
}

fn view(drawn: &Drawn, view: &View) -> Markup {
    match &view.shape {
        Shape::Row(views) => keyed(
            view,
            "row",
            Some(format!("grid-template-columns: {}", spans(views))),
            html! { @for child in views { (self::view(drawn, child)) } },
        ),
        Shape::Column(views) => keyed(
            view,
            "column",
            None,
            html! { @for child in views { (self::view(drawn, child)) } },
        ),
        Shape::Section { open, views } => keyed(
            view,
            "section",
            None,
            html! {
                details open[*open] {
                    summary { (view.title.as_deref().unwrap_or("Details")) }
                    div.column { @for child in views { (self::view(drawn, child)) } }
                }
            },
        ),
        Shape::Tabs { name, tabs, shown } => keyed(
            view,
            "tabs",
            None,
            html! {
                div.strip role="tablist" {
                    @for (place, (title, _)) in tabs.iter().enumerate() {
                        button.set type="button" role="tab" aria-selected=(place == *shown) data-target={ "~" (name) } data-state=(json!([title]).to_string()) { (title) }
                    }
                }
                @if let Some((_, views)) = tabs.get(*shown) {
                    div.column role="tabpanel" { @for child in views { (self::view(drawn, child)) } }
                }
            },
        ),
        Shape::Text(text) => keyed(view, "text", None, markdown(text)),
        Shape::Chart(chart) => card(drawn, view, &chart.from, chart_body(drawn, view, chart)),
        Shape::Grid(grid) => card(
            drawn,
            view,
            &grid.from,
            match drawn.data.rows(&grid.from) {
                Err(error) => html! { div.error { (error) } },
                Ok(rows) => self::grid(
                    drawn.report(),
                    grid,
                    &rows,
                    grid.detail
                        .as_deref()
                        .map(|detail| drawn.url(&format!("detail/{detail}")))
                        .as_deref(),
                ),
            },
        ),
        Shape::Stat(stat) => self::stat(drawn, view, stat),
        Shape::Pivot(pivot) => card(drawn, view, &pivot.from, pivot_body(drawn, pivot)),
    }
}

/// A view's card, with its title, its note, and a menu of its data.
fn card(drawn: &Drawn, view: &View, dataset: &str, body: Markup) -> Markup {
    let hint = match &view.shape {
        Shape::Chart(chart) => match (&chart.pick, &chart.brush, &chart.link, &chart.detail) {
            (Some(_), _, _, _) => Some("Click to filter, shift-click to add"),
            (None, Some(_), _, _) => Some("Drag across to zoom, double-click to reset"),
            (None, None, Some(_), _) => Some("Click to open"),
            (None, None, None, Some(_)) => Some("Click for the rows behind it"),
            _ => None,
        },
        _ => None,
    };
    let rows = drawn.url(&format!("rows/{dataset}"));
    let download = |extension: &str| drawn.url(&format!("{dataset}.{extension}"));
    keyed(
        view,
        "card",
        None,
        html! {
            div.head {
                h2 { (view.title.as_deref().unwrap_or_default()) @if let Some(hint) = hint { span.hint { (hint) } } }
                details.menu {
                    summary aria-label="Data" { "⋯" }
                    div.pop {
                        button type="button" data-rows=(rows) data-title=(view.title.as_deref().unwrap_or(dataset)) { "View rows" }
                        a href=(download("csv")) { "Download CSV" }
                        a href=(download("json")) { "Download JSON" }
                        a href=(download("parquet")) { "Download Parquet" }
                    }
                }
            }
            @if let Some(note) = &view.note { p.note { (note) } }
            (body)
        },
    )
}

/// Markdown as HTML, with any HTML in it escaped and links only to the web or the page's
/// own server.
pub fn markdown(text: &str) -> Markup {
    use pulldown_cmark::{CowStr, Event, Options, Parser, Tag};
    let safe = |url: &CowStr| {
        let lower = url.to_ascii_lowercase();
        let scheme = lower.split_once(':').map(|(scheme, _)| scheme.to_string());
        match scheme {
            Some(scheme) if !scheme.contains('/') && !scheme.contains('?') && !scheme.contains('#') => {
                matches!(scheme.as_str(), "http" | "https" | "mailto")
            }
            _ => true,
        }
    };
    let events =
        Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH).map(|event| match event {
            Event::Html(html) | Event::InlineHtml(html) => Event::Text(html),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) if !safe(&dest_url) => Event::Start(Tag::Link {
                link_type,
                dest_url: "#".into(),
                title,
                id,
            }),
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) if !safe(&dest_url) => Event::Start(Tag::Image {
                link_type,
                dest_url: "#".into(),
                title,
                id,
            }),
            event => event,
        });
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events);
    PreEscaped(html)
}

fn chart_body(drawn: &Drawn, view: &View, chart: &Chart) -> Markup {
    let rows = match drawn.data.rows(&chart.from) {
        Err(error) => return html! { div.error { (error) } },
        Ok(rows) => rows,
    };
    if rows.rows.is_empty() {
        return html! { p.note { "No rows." } };
    }
    let spec = match self::chart(drawn, chart, &rows) {
        Ok(spec) => spec,
        Err(error) => return html! { div.error { (error) } },
    };
    let x = chart.x.as_deref().map(|x| Field::new(drawn.report(), &rows, x));
    let time = x.as_ref().is_some_and(|x| x.measure == Measure::Temporal);
    html! {
        div.chart
            data-spec=(spec)
            data-pick=[chart.pick.as_deref()]
            data-brush=[chart.brush.as_deref()]
            data-time[time]
            data-link=[chart.link.as_deref()]
            data-detail=[chart.detail.as_deref().map(|detail| drawn.url(&format!("detail/{detail}")))]
            data-title=[view.title.as_deref()] {}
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

const SCHEMA: &str = "https://vega.github.io/schema/vega-lite/v6.json";

/// The Vega-Lite spec of a chart of `rows`.
///
/// A line or area has a rule that follows the pointer, whose tooltip has every series at
/// that `x`. A chart that picks, or whose series are a param's values, shows the param's
/// values bright and the rest faint while it shows any of them; one with a legend of series
/// does the same for a series clicked in the legend. A `color` column named as a param
/// has its colours in the order of the param's options.
fn chart<'a>(drawn: &'a Drawn, chart: &'a Chart, rows: &Rows) -> Result<String, String> {
    let report = drawn.report();
    fn column<'a>(report: &'a Report, rows: &Rows, name: &'a Option<String>) -> Option<Field<'a>> {
        name.as_deref().map(|name| Field::new(report, rows, name))
    }
    let column = |name: &'a Option<String>| column(report, rows, name);
    let (x, y, color, size) = (
        column(&chart.x),
        column(&chart.y),
        column(&chart.color),
        column(&chart.size),
    );
    for field in [&x, &y, &color, &size].into_iter().flatten() {
        if !rows.columns.iter().any(|known| known == field.name) {
            return Err(format!(
                "data {:?} has no column {:?}, only {}",
                chart.from,
                field.name,
                rows.columns.join(", ")
            ));
        }
    }
    let domain = chart.color.as_deref().or(match chart.mark {
        Mark::Pie | Mark::Box => chart.x.as_deref(),
        _ => None,
    });
    let domain = domain.and_then(|name| (drawn.domain)(name));
    let domain = domain.as_deref();
    // The column whose values the chart shows bright while a param has any of them.
    let series = chart
        .pick
        .as_deref()
        .or(chart.color.as_deref().filter(|_| chart.mark != Mark::Heatmap));
    let shown = |name: &str, values: &[String]| {
        rows.rows
            .iter()
            .any(|row| row.get(name).is_some_and(|value| values.contains(&text(value))))
    };
    let picked = series
        .map(|name| (name, drawn.picked(name)))
        .filter(|(name, values)| shown(name, values));
    let highlight = |encoding: &mut Map<String, Json>, params: &mut Vec<Json>, legend: Option<&Field>| {
        if let Some((name, values)) = &picked {
            let test = format!("indexof({}, toString(datum[{}])) >= 0", json!(values), json!(name));
            encoding.insert(
                "opacity".into(),
                json!({ "condition": { "test": test, "value": 1 }, "value": 0.3 }),
            );
        } else if let Some(legend) = legend {
            params.push(json!({ "name": "focus", "select": { "type": "point", "fields": [field(legend.name)] }, "bind": "legend" }));
            encoding.insert(
                "opacity".into(),
                json!({ "condition": { "param": "focus", "value": 1 }, "value": 0.2 }),
            );
        }
    };
    let mut spec = json!({
        "$schema": SCHEMA,
        "width": "container",
        "autosize": { "type": "fit-x", "contains": "padding" },
        "data": { "values": rows.rows },
    });
    let mut layers: Vec<Json> = Vec::new();
    let mut height = json!(chart.height.unwrap_or(260));
    match chart.mark {
        Mark::Bar | Mark::Line | Mark::Area | Mark::Point | Mark::Heatmap | Mark::Combo => {
            let (x, y) = (
                x.as_ref().ok_or("a chart names its x")?,
                y.as_ref().ok_or("a chart names its y")?,
            );
            let horizontal = x.measure == Measure::Quantitative && y.measure == Measure::Nominal;
            let mut encoding = Map::new();
            encoding.insert("x".into(), x.axis());
            encoding.insert("y".into(), y.axis());
            let mut tips = vec![x.tip(), y.tip()];
            if let Some(color) = &color {
                encoding.insert("color".into(), color.legend(domain));
                tips.push(color.tip());
            }
            if let Some(size) = &size {
                let mut sized = size.encode();
                sized.insert("legend".into(), json!({ "title": size.title }));
                encoding.insert("size".into(), Json::Object(sized));
                tips.push(size.tip());
            }
            encoding.insert("tooltip".into(), Json::Array(tips));
            if let Some(stack) = &chart.stack {
                let along = if horizontal { "x" } else { "y" };
                encoding[along]["stack"] = match stack.as_str() {
                    "none" => Json::Null,
                    how => json!(how),
                };
                if stack == "normalize" {
                    encoding[along]["axis"] = json!({ "format": ".0%" });
                    let measure = if horizontal { x } else { y };
                    encoding[along]["title"] = json!(format!("Share of {}", measure.title.to_lowercase()));
                }
            }
            let mut params = Vec::new();
            let legend = color.as_ref().filter(|_| chart.mark != Mark::Heatmap);
            highlight(&mut encoding, &mut params, legend);
            if chart.brush.is_some() {
                params.push(json!({ "name": "brush", "select": { "type": "interval", "encodings": ["x"] } }));
            }
            let mut mark = match chart.mark {
                Mark::Bar | Mark::Combo => {
                    let mut mark = json!({ "type": "bar" });
                    mark[if horizontal { "height" } else { "width" }] = json!({ "band": 0.7 });
                    if color.is_none() {
                        mark["cornerRadiusEnd"] = json!(4);
                    }
                    mark
                }
                Mark::Line => json!({ "type": "line", "interpolate": "monotone", "point": rows.rows.len() <= 24 }),
                Mark::Area => json!({ "type": "area", "interpolate": "monotone", "line": true, "fillOpacity": 0.3 }),
                Mark::Point => {
                    json!({ "type": "point", "filled": true, "size": if size.is_some() { Json::Null } else { json!(70) } })
                }
                _ => json!({ "type": "rect" }),
            };
            if mark["size"].is_null() {
                if let Json::Object(mark) = &mut mark {
                    mark.remove("size");
                }
            }
            if chart.pick.is_some() || chart.link.is_some() || chart.detail.is_some() {
                mark["cursor"] = json!("pointer");
            }
            if chart.mark == Mark::Combo {
                encoding.insert("color".into(), json!({ "datum": y.title, "legend": { "title": null } }));
            }
            if y.measure == Measure::Nominal && chart.height.is_none() {
                height = json!({ "step": if chart.mark == Mark::Heatmap { 30 } else { 28 } });
            }
            let mut drawn_layer = json!({ "mark": mark, "encoding": encoding });
            if !params.is_empty() {
                drawn_layer["params"] = Json::Array(params);
            }
            layers.push(drawn_layer);
            if let (Mark::Combo, Some(line)) = (chart.mark, &chart.line) {
                let line = Field::new(report, rows, line);
                let mut over = line.axis();
                over["title"] = Json::Null;
                layers.push(json!({
                    "mark": { "type": "line", "interpolate": "monotone", "point": true },
                    "encoding": { "x": x.axis(), "y": over, "color": { "datum": line.title }, "tooltip": [x.tip(), line.tip()] },
                }));
                layers[0]["encoding"]["y"]["title"] = Json::Null;
            }
            if matches!(chart.mark, Mark::Line | Mark::Area) && x.measure != Measure::Nominal && chart.facet.is_none() {
                layers.push(hover(x, y, color.as_ref(), domain, rows));
            }
            if chart.trend {
                layers.push(trend(x, y, color.as_ref()));
            }
        }
        Mark::Pie => {
            let (x, y) = (
                x.as_ref().ok_or("a pie names its x")?,
                y.as_ref().ok_or("a pie names its y")?,
            );
            let mut encoding = Map::new();
            let mut theta = y.encode();
            theta.insert("stack".into(), json!(true));
            encoding.insert("theta".into(), Json::Object(theta));
            encoding.insert("color".into(), x.legend(domain));
            encoding.insert("tooltip".into(), json!([x.tip(), y.tip()]));
            let mut params = Vec::new();
            highlight(&mut encoding, &mut params, Some(x));
            let mut mark = json!({ "type": "arc", "padAngle": 0.01, "cornerRadius": 3 });
            if chart.donut {
                mark["innerRadius"] = json!(60);
            }
            if chart.pick.is_some() {
                mark["cursor"] = json!("pointer");
            }
            let mut layer = json!({ "mark": mark, "encoding": encoding });
            if !params.is_empty() {
                layer["params"] = Json::Array(params);
            }
            layers.push(layer);
        }
        Mark::Histogram => {
            let x = x.as_ref().ok_or("a histogram names its x")?;
            let mut along = x.encode();
            along.insert("bin".into(), json!({ "maxbins": chart.bins.unwrap_or(30) }));
            if let Some(format) = x.format {
                along.insert("axis".into(), json!({ "format": format.pattern }));
            }
            let mut encoding = json!({
                "x": along,
                "y": { "aggregate": "count", "type": "quantitative", "title": "Count" },
                "tooltip": [
                    { "field": field(x.name), "bin": { "maxbins": chart.bins.unwrap_or(30) }, "type": "quantitative", "title": x.title },
                    { "aggregate": "count", "type": "quantitative", "title": "Count" },
                ],
            });
            if let Some(color) = &color {
                encoding["color"] = color.legend(domain);
            }
            layers.push(json!({ "mark": { "type": "bar", "binSpacing": 1 }, "encoding": encoding }));
        }
        Mark::Box => {
            let y = y.as_ref().ok_or("a box plot names its y")?;
            let mut encoding = Map::new();
            match &x {
                Some(x) => {
                    encoding.insert("x".into(), x.axis());
                    encoding.insert("y".into(), y.axis());
                    encoding.insert("color".into(), {
                        let mut legend = x.legend(domain);
                        legend["legend"] = Json::Null;
                        legend
                    });
                }
                None => {
                    encoding.insert("x".into(), y.axis());
                    height = json!(chart.height.unwrap_or(90));
                }
            }
            layers.push(json!({ "mark": { "type": "boxplot", "extent": 1.5, "size": 24 }, "encoding": encoding }));
        }
        Mark::Funnel => {
            let (x, y) = (
                x.as_ref().ok_or("a funnel names its x")?,
                y.as_ref().ok_or("a funnel names its y")?,
            );
            let value = json!(field(y.name));
            let first = rows
                .rows
                .first()
                .and_then(|row| row.get(y.name))
                .and_then(Json::as_f64)
                .unwrap_or(0.0);
            spec["transform"] = json!([
                { "calculate": format!("-datum[{value}] / 2"), "as": "_low" },
                { "calculate": format!("datum[{value}] / 2"), "as": "_high" },
                { "calculate": format!("{first} > 0 ? datum[{value}] / {first} : null"), "as": "_share" },
            ]);
            let mut stage = x.encode();
            stage.insert("axis".into(), json!({ "title": null }));
            let format = y
                .format
                .map(|format| format.pattern.clone())
                .unwrap_or_else(|| ",.0f".to_string());
            layers.push(json!({
                "mark": { "type": "bar", "cornerRadius": 4, "cursor": if chart.pick.is_some() { "pointer" } else { "default" } },
                "encoding": {
                    "y": stage,
                    "x": { "field": "_low", "type": "quantitative", "axis": null },
                    "x2": { "field": "_high" },
                    "tooltip": [x.tip(), y.tip(), { "field": "_share", "type": "quantitative", "format": ".1%", "title": "Of the first" }],
                },
            }));
            layers.push(json!({
                "mark": { "type": "text", "align": "left", "dx": 6, "fontWeight": 600 },
                "encoding": {
                    "y": { "field": field(x.name), "type": "nominal", "sort": null },
                    "x": { "field": "_high", "type": "quantitative" },
                    "text": { "field": field(y.name), "type": "quantitative", "format": format },
                },
            }));
            if chart.height.is_none() {
                height = json!({ "step": 44 });
            }
        }
        Mark::Waterfall => {
            let (x, y) = (
                x.as_ref().ok_or("a waterfall names its x")?,
                y.as_ref().ok_or("a waterfall names its y")?,
            );
            let mut steps = Vec::new();
            let mut total = 0.0;
            for row in &rows.rows {
                let change = row.get(y.name).and_then(Json::as_f64).unwrap_or(0.0);
                let mut step = row.clone();
                step.insert("_start".into(), json!(total));
                total += change;
                step.insert("_end".into(), json!(total));
                step.insert(
                    "_kind".into(),
                    json!(if change >= 0.0 { "Increase" } else { "Decrease" }),
                );
                steps.push(Json::Object(step));
            }
            if let Some(label) = &chart.total {
                steps.push(json!({ x.name: label, y.name: total, "_start": 0, "_end": total, "_kind": "Total" }));
            }
            spec["data"] = json!({ "values": steps });
            let mut along = x.encode();
            along.insert("sort".into(), Json::Null);
            let mut start = json!({ "field": "_start", "type": "quantitative", "title": y.title });
            if let Some(format) = y.format {
                start["axis"] = json!({ "format": format.pattern });
            }
            layers.push(json!({
                "mark": { "type": "bar", "width": { "band": 0.7 }, "cornerRadius": 2 },
                "encoding": {
                    "x": along,
                    "y": start,
                    "y2": { "field": "_end" },
                    "color": { "field": "_kind", "type": "nominal", "scale": { "domain": ["Increase", "Decrease", "Total"], "range": "diverge" }, "legend": { "title": null } },
                    "tooltip": [x.tip(), y.tip(), { "field": "_end", "type": "quantitative", "title": "Running total", "format": y.format.map(|format| format.pattern.clone()).unwrap_or_else(|| ",.2~f".to_string()) }],
                },
            }));
        }
        Mark::Map => return map(drawn, chart, rows),
    }
    for rule in &chart.rules {
        layers.extend(self::rule(rule, x.as_ref()));
    }
    let drawn_spec = if layers.len() == 1 {
        layers.pop().unwrap_or_default()
    } else {
        json!({ "layer": layers })
    };
    if let Some(facet) = &chart.facet {
        let facet = Field::new(report, rows, facet);
        let mut inner = drawn_spec;
        inner["width"] = json!(240);
        inner["height"] = if height.is_object() { json!(180) } else { height };
        spec["facet"] = json!({ "field": field(facet.name), "type": "nominal", "title": null, "sort": null });
        spec["columns"] = json!(3);
        spec["spec"] = inner;
        spec["resolve"] = json!({ "scale": { "y": "shared" } });
        if let Json::Object(spec) = &mut spec {
            spec.remove("width");
            spec.remove("autosize");
        }
    } else {
        spec["height"] = height;
        if let (Json::Object(spec), Json::Object(drawn_spec)) = (&mut spec, drawn_spec) {
            spec.extend(drawn_spec);
        }
    }
    Ok(spec.to_string())
}

/// A dashed line across a chart at a rule's value, with its label.
fn rule(rule: &crate::report::Rule, x: Option<&Field>) -> Vec<Json> {
    let mut at = json!({ "datum": rule.value });
    if rule.axis == "x" && x.is_some_and(|x| x.measure == Measure::Temporal) {
        at["type"] = json!("temporal");
    }
    let mut layers = vec![json!({
        "mark": { "type": "rule", "strokeDash": [4, 4], "strokeWidth": 1.5 },
        "encoding": { rule.axis: at },
    })];
    if let Some(label) = &rule.label {
        let mark = match rule.axis {
            "y" => {
                json!({ "type": "text", "align": "right", "baseline": "bottom", "dy": -3, "x": "width", "fontSize": 11 })
            }
            _ => json!({ "type": "text", "align": "left", "baseline": "top", "dx": 4, "y": 0, "fontSize": 11 }),
        };
        layers.push(json!({ "mark": mark, "encoding": { rule.axis: at, "text": { "value": label } } }));
    }
    layers
}

/// A dashed line of the linear regression of `y` on `x`, for each series.
fn trend(x: &Field, y: &Field, color: Option<&Field>) -> Json {
    let mut transform = Vec::new();
    let mut along = x.name.to_string();
    if x.measure == Measure::Temporal {
        transform.push(json!({ "calculate": format!("toDate(datum[{}])", json!(x.name)), "as": "_t" }));
        along = "_t".to_string();
    }
    let mut regression = json!({ "regression": field(y.name), "on": field(&along) });
    if let Some(color) = color {
        regression["groupby"] = json!([field(color.name)]);
    }
    transform.push(regression);
    let mut encoding = json!({
        "x": { "field": field(&along), "type": if x.measure == Measure::Temporal { "temporal" } else { "quantitative" } },
        "y": { "field": field(y.name), "type": "quantitative" },
    });
    if let Some(color) = color {
        encoding["color"] = json!({ "field": field(color.name), "type": "nominal" });
    }
    json!({ "transform": transform, "mark": { "type": "line", "strokeDash": [6, 4], "strokeWidth": 1.5, "opacity": 0.8 }, "encoding": encoding })
}

/// A map of the world's countries, shaded by `color` where `key` names them, or with
/// points at `lat` and `lon`.
fn map(drawn: &Drawn, chart: &Chart, rows: &Rows) -> Result<String, String> {
    let report = drawn.report();
    let world =
        json!({ "url": assets::url("world-110m.json"), "format": { "type": "topojson", "feature": "countries" } });
    let land = json!({ "data": world, "mark": { "type": "geoshape" } });
    let height = chart.height.unwrap_or(360);
    let points = chart.lat.as_ref().zip(chart.lon.as_ref());
    let layer = if let Some((lat, lon)) = points {
        let mut encoding = json!({
            "latitude": { "field": field(lat), "type": "quantitative" },
            "longitude": { "field": field(lon), "type": "quantitative" },
        });
        let mut tips = Vec::new();
        if let Some(key) = &chart.key {
            tips.push(Field::new(report, rows, key).tip());
        }
        if let Some(size) = &chart.size {
            let size = Field::new(report, rows, size);
            encoding["size"] =
                json!({ "field": field(size.name), "type": "quantitative", "legend": { "title": size.title } });
            tips.push(size.tip());
        }
        if let Some(color) = &chart.color {
            let color = Field::new(report, rows, color);
            encoding["color"] = color.legend(None);
            tips.push(color.tip());
        }
        encoding["tooltip"] = Json::Array(tips);
        json!({ "data": { "values": rows.rows }, "mark": { "type": "circle", "opacity": 0.8, "stroke": "white", "strokeWidth": 1 }, "encoding": encoding })
    } else {
        let key = chart.key.as_deref().unwrap_or_default();
        let color = Field::new(report, rows, chart.color.as_deref().unwrap_or_default());
        let mut values = Vec::new();
        let mut unknown = Vec::new();
        for row in &rows.rows {
            let Some(name) = row.get(key).map(text) else { continue };
            match assets::country(&name) {
                Some(id) => {
                    let mut row = row.clone();
                    row.insert("_id".into(), json!(id));
                    values.push(Json::Object(row));
                }
                None => unknown.push(name),
            }
        }
        if values.is_empty() && !unknown.is_empty() {
            return Err(format!(
                "no value of {key:?} names a country, such as {:?}; use English names or ISO codes",
                unknown[0]
            ));
        }
        let mut shade = color.legend(None);
        shade["scale"] = json!({ "zero": false });
        let key_field = Field::new(report, rows, key);
        json!({
            "data": world,
            "transform": [{ "lookup": "id", "from": { "data": { "values": values }, "key": "_id", "fields": [key, color.name] } }],
            "mark": { "type": "geoshape", "cursor": if chart.pick.is_some() { "pointer" } else { "default" } },
            "encoding": { "color": shade, "tooltip": [key_field.tip(), color.tip()] },
        })
    };
    let mut layer = layer;
    if let Some(pick) = &chart.pick {
        let values = drawn.picked(pick);
        if !values.is_empty() {
            let test = format!("indexof({}, toString(datum[{}])) >= 0", json!(values), json!(pick));
            layer["encoding"]["opacity"] = json!({ "condition": { "test": test, "value": 1 }, "value": 0.35 });
        }
    }
    Ok(json!({
        "$schema": SCHEMA,
        "width": "container",
        "height": height,
        "autosize": { "type": "fit-x", "contains": "padding" },
        "projection": { "type": "equalEarth" },
        "layer": [land, layer],
    })
    .to_string())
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

/// A stat's card: its label, its number, the change in it, a line of its trend and a bar
/// of how near it is to its target.
fn stat(drawn: &Drawn, view: &View, stat: &Stat) -> Markup {
    let report = drawn.report();
    let label = stat
        .label
        .clone()
        .or(view.title.clone())
        .unwrap_or_else(|| report.label(&stat.value));
    let body = match drawn.data.rows(&stat.from) {
        Err(error) => html! { div.error { (error) } },
        Ok(rows) => {
            let row = rows.rows.first();
            let value = row.and_then(|row| row.get(&stat.value)).unwrap_or(&Json::Null);
            let change = stat
                .change
                .as_deref()
                .and_then(|column| Some((column, row?.get(column)?.as_f64()?)));
            let trend = stat.trend.as_ref().and_then(|trend| {
                let rows = drawn.data.rows(&trend.from).ok().filter(|rows| !rows.rows.is_empty())?;
                Some(spark(report, &trend.x, &trend.y, &rows))
            });
            let near = stat.target.zip(value.as_f64()).filter(|(target, _)| *target != 0.0);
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
                @if let Some((target, value)) = near {
                    @let share = (value / target).clamp(0.0, 1.0);
                    div.target title={ (format!("{:.0}", value / target * 100.0)) "% of the target" } {
                        span.track { i style=(format!("--share: {share:.4}")) {} }
                        span.of { "of " (number(report, &stat.value, &json!(target), STAT)) }
                    }
                }
                @if let Some(spec) = trend { div.spark.chart data-spec=(spec) {} }
            }
        }
    };
    keyed(
        view,
        "card stat",
        None,
        html! {
            div.label { (label) }
            (body)
        },
    )
}

/// A small line of `y` over `x`, with no axes.
fn spark(report: &Report, x: &str, y: &str, rows: &Rows) -> String {
    let x = Field::new(report, rows, x);
    let y = Field::new(report, rows, y);
    let mut along = x.encode();
    along.insert("axis".into(), Json::Null);
    json!({
        "$schema": SCHEMA,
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

/// `template` with each `{column}` in it replaced by the row's value of the column.
fn fill(template: &str, row: &Map<String, Json>) -> String {
    let mut filled = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        filled.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let value = row.get(&after[..close]).map(text).unwrap_or_default();
                filled.push_str(&encode(&[(String::new(), value)])[1..]);
                rest = &after[close + 1..];
            }
            None => {
                filled.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    filled.push_str(rest);
    filled
}

/// A URL that a link may go to: the web, or the page's own server.
fn safe(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with('/')
        || lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with('?')
        || lower.starts_with("mailto:")
}

/// A grid of `rows`, whose rows open `detail`, if given, with the row clicked.
pub fn grid(report: &Report, grid: &Grid, rows: &Rows, detail: Option<&str>) -> Markup {
    let columns = grid.columns.as_ref().unwrap_or(&rows.columns);
    let numeric = |column: &String| matches!(first(rows, column), Some(Json::Number(_)));
    let range = |column: &String| {
        rows.rows
            .iter()
            .filter_map(|row| row.get(column)?.as_f64())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), value| {
                (low.min(value), high.max(value))
            })
    };
    let largest = |column: &String| {
        let (low, high) = range(column);
        low.abs().max(high.abs())
    };
    let bars: HashMap<&String, f64> = grid
        .bars
        .iter()
        .filter(|column| numeric(column))
        .map(|column| (column, largest(column)))
        .collect();
    let heat: HashMap<&String, (f64, f64)> = grid
        .heat
        .iter()
        .filter(|column| numeric(column))
        .map(|column| (column, range(column)))
        .collect();
    let links: HashMap<&str, &str> = grid
        .links
        .iter()
        .map(|(column, url)| (column.as_str(), url.as_str()))
        .collect();
    let totals: Vec<Option<f64>> = columns
        .iter()
        .map(|column| numeric(column).then(|| rows.rows.iter().filter_map(|row| row.get(column)?.as_f64()).sum()))
        .collect();
    html! {
        div.scroll {
            table.grid.freeze[grid.freeze] data-page=[grid.page] data-detail=[detail] {
                thead { tr { @for column in columns { th class=[numeric(column).then_some("number")] { (report.label(column)) } } } }
                tbody {
                    @for row in &rows.rows {
                        @let link = grid.link.as_deref().map(|link| fill(link, row)).filter(|link| safe(link));
                        @let detail = grid.detail.is_some().then(|| Json::Object(row.clone()).to_string());
                        tr data-link=[link] data-row=[detail] {
                            @for column in columns {
                                @let value = row.get(column).unwrap_or(&Json::Null);
                                @let written = match value.as_f64() { Some(_) => number(report, column, value, ""), None => text(value) };
                                @let href = links.get(column.as_str()).map(|link| fill(link, row)).filter(|link| safe(link));
                                @let content = html! {
                                    @match href { Some(href) => a href=(href) { (written) }, None => (written) }
                                };
                                @match value.as_f64() {
                                    Some(number) => {
                                        @let share = bars.get(column).filter(|largest| **largest > 0.0).map(|largest| format!("--share: {:.4}", number.abs() / largest));
                                        @let shade = heat.get(column).filter(|(low, high)| high > low).map(|(low, high)| format!("--heat: {:.3}", (number - low) / (high - low)));
                                        td.number.heat[shade.is_some()] style=[shade] data-value=(number) {
                                            @match share {
                                                Some(share) => div.bar { span.track { i style=(share) {} } span { (content) } },
                                                None => (content),
                                            }
                                        }
                                    },
                                    None => td { (content) },
                                }
                            }
                        }
                    }
                }
                @if grid.totals {
                    tfoot {
                        tr {
                            @for (place, (column, total)) in columns.iter().zip(&totals).enumerate() {
                                @match total {
                                    Some(total) => td.number { (number(report, column, &json!(total), "")) },
                                    None if place == 0 => td { "Total" },
                                    None => td {},
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The grid of the rows of a dataset, for the drawer.
pub fn rows(report: &Report, rows: &Rows) -> String {
    let grid = Grid {
        from: String::new(),
        columns: None,
        bars: Vec::new(),
        heat: Vec::new(),
        totals: false,
        page: Some(50),
        links: Vec::new(),
        freeze: true,
        detail: None,
        link: None,
    };
    html! {
        p.note { (rows.rows.len()) " rows" @if rows.cut { ", the first of more" } }
        (self::grid(report, &grid, rows, None))
    }
    .into_string()
}

fn pivot_body(drawn: &Drawn, pivot: &Pivot) -> Markup {
    let report = drawn.report();
    let by: Vec<String> = pivot.rows.iter().chain(&pivot.columns).cloned().collect();
    let measures: Vec<(String, &str)> = pivot
        .values
        .iter()
        .map(|(column, how)| (column.clone(), how.name()))
        .collect();
    let leaves = match drawn.data.leaves(&pivot.from, &by, &measures) {
        Ok(leaves) => leaves,
        Err(error) => return html! { div.error { (error) } },
    };
    let cells = pivot::cells(pivot, &leaves.rows);
    let measure = |(column, how): &(String, How)| match how {
        How::Count if column == "*" => "Count".to_string(),
        How::Sum => report.label(column),
        how => format!("{} ({})", report.label(column), how.name()),
    };
    let write = |(column, how): &(String, How), value: Option<f64>| match value {
        None => String::new(),
        Some(value) => match (how, report.format(column)) {
            (How::Count, _) => Format::parse(",d")
                .map(|format| format.write(value))
                .unwrap_or_default(),
            (_, Some(format)) => format.write(value),
            _ => Format::parse(",.2~f")
                .map(|format| format.write(value))
                .unwrap_or_default(),
        },
    };
    let per = pivot.values.len();
    let mut heads: Vec<String> = cells
        .columns
        .iter()
        .map(|column| column.iter().map(text).collect::<Vec<_>>().join(" · "))
        .collect();
    if pivot.columns.is_empty() {
        heads = vec![String::new()];
    }
    if cells.across {
        heads.push("Total".to_string());
    }
    // The range of each measure's cells across the lines at the deepest level, which
    // `heat` shades by.
    let mut largest = vec![0.0f64; per];
    let mut smallest = vec![0.0f64; per];
    for line in cells.lines.iter().filter(|line| line.leaf) {
        for (place, cell) in line.cells.iter().enumerate() {
            if let Some(value) = cell {
                let measure = place % per;
                largest[measure] = largest[measure].max(*value);
                smallest[measure] = smallest[measure].min(*value);
            }
        }
    }
    let open = pivot.open;
    html! {
        div.scroll {
            table.grid.pivot.freeze {
                thead {
                    @if !pivot.columns.is_empty() {
                        tr {
                            th { (pivot.columns.iter().map(|column| report.label(column)).collect::<Vec<_>>().join(" · ")) }
                            @for head in &heads { th.number colspan=(per) { (head) } }
                        }
                    }
                    tr {
                        th { (pivot.rows.iter().map(|column| report.label(column)).collect::<Vec<_>>().join(" › ")) }
                        @for _ in &heads { @for value in &pivot.values { th.number { (measure(value)) } } }
                    }
                }
                tbody {
                    @for line in &cells.lines {
                        @let depth = line.path.len();
                        @let total = depth == 0;
                        @let path = Json::Array(line.path.clone()).to_string();
                        @let parent = (depth > 1).then(|| Json::Array(line.path[..depth - 1].to_vec()).to_string());
                        @let hidden = depth > open;
                        @let closed = !line.leaf && depth >= open;
                        tr.total[total] .hidden[hidden] data-depth=(depth) data-path=(path) data-parent=[parent] aria-expanded=[(!line.leaf && !total).then_some(if closed { "false" } else { "true" })] {
                            td.level style=(format!("--depth: {}", depth.saturating_sub(1))) {
                                @if !line.leaf && !total { button.toggle type="button" aria-label="Open or close" {} }
                                @if total { "Total" } @else { (line.path.last().map(text).unwrap_or_default()) }
                            }
                            @for (place, cell) in line.cells.iter().enumerate() {
                                @let value = &pivot.values[place % per];
                                @let shade = (pivot.heat && line.leaf).then_some(()).and(*cell).filter(|_| largest[place % per] > smallest[place % per]).map(|cell| format!("--heat: {:.3}", (cell - smallest[place % per]) / (largest[place % per] - smallest[place % per])));
                                td.number.heat[shade.is_some()] style=[shade] { (write(value, *cell)) }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_escapes_html_and_drops_links_that_run_script() {
        let html = markdown(
            "<script>alert(1)</script>\n\nSee [x](javascript:alert(1)) [y](/r/sales) [z](https://example.com)",
        )
        .into_string();
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("href=\"#\""), "{html}");
        assert!(html.contains("href=\"/r/sales\""), "{html}");
        assert!(html.contains("href=\"https://example.com\""), "{html}");
    }

    #[test]
    fn a_link_is_filled_from_its_row_and_only_to_the_web() {
        let serde_json::Value::Object(row) = json!({ "id": "a b&c", "n": 3 }) else {
            unreachable!()
        };
        assert_eq!(fill("/r/customer?id={id}&n={n}", &row), "/r/customer?id=a+b%26c&n=3");
        assert!(safe("/r/x") && safe("https://x.io") && !safe("javascript:alert(1)") && !safe(" data:text/html,x"));
    }
}
