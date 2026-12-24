//! Reads a report's params from a request's query, with the functions of each param's
//! control in Lua, and draws each control from the `ui` blocks it gives.
//!
//!   query     a request's params as text, by key:
//!             `region=uk&region=fr&when=custom&when.from=2026-01-01`
//!   state     a param's text from the query: its values, under its name, and its parts,
//!             under `name.part`; an empty text is no value, so `region=` is a state of
//!             none, which a param's default does not replace
//!   value     what a control's `read()` makes of a state, which datasets are given
//!   event     a change to one param's state that the page asks for in its query:
//!             `_event=pick&_target=region&_value=uk&_add=1`, from a click on a chart;
//!             `_event=brush&_target=when&_from=..&_to=..`, from a drag across one; or
//!             `_event=set&_target=geo&_state=["EMEA"]`, from a `ui.button`
//!   tab       a key of the query that starts with `~` and names a `tabs` view, whose
//!             value is the title of the tab shown: `~detail=Customers`
//!
//! NOTE: eagle.js sends every control's inputs, and a hidden input of no value under
//! each param's name, so that a state of no values reaches the server as `name=`.

use std::collections::HashMap;

use anyhow::{anyhow, bail, Context, Result};
use maud::{html, Markup};
use mlua::{Function, Table, Value};
use serde_json::{json, Value as Json};

use crate::pool::Worker;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub values: Vec<String>,
    pub parts: Vec<(String, String)>,
}

impl State {
    /// The state of `name` in `query`, or `None` if the query does not name it.
    fn of(name: &str, query: &[(String, String)]) -> Option<State> {
        let prefix = format!("{name}.");
        let mut named = false;
        let mut state = State::default();
        for (key, text) in query {
            if key == name {
                named = true;
                if !text.is_empty() {
                    state.values.push(text.clone());
                }
            } else if let Some(part) = key.strip_prefix(&prefix) {
                named = true;
                if !text.is_empty() {
                    state.parts.push((part.to_string(), text.clone()));
                }
            }
        }
        named.then_some(state)
    }

    /// A state from Lua: text, a number, true, or a table of values in order and parts by
    /// name.
    fn read(value: &Value) -> Result<State> {
        let mut state = State::default();
        match value {
            Value::Nil | Value::Boolean(false) => {}
            Value::Boolean(true) => state.values.push("1".to_string()),
            Value::Table(table) => {
                for pair in table.pairs::<Value, Value>() {
                    let (key, value) = pair?;
                    match key {
                        Value::Integer(_) => state.values.push(text(&value)?),
                        Value::String(key) => state.parts.push((key.to_str()?.to_string(), text(&value)?)),
                        _ => bail!("a state has values in order and parts by name"),
                    }
                }
            }
            value => state.values.push(text(value)?),
        }
        Ok(state)
    }

    /// A state from the JSON of a `ui.button`: a list of values, each text or an object
    /// of parts.
    fn json(given: &Json) -> State {
        let mut state = State::default();
        let text = |value: &Json| match value {
            Json::String(text) => text.clone(),
            other => other.to_string(),
        };
        for value in given.as_array().into_iter().flatten() {
            match value {
                Json::Object(parts) => state
                    .parts
                    .extend(parts.iter().map(|(part, value)| (part.clone(), text(value)))),
                Json::Null => {}
                value => state.values.push(text(value)),
            }
        }
        state
    }

    fn lua(&self, worker: &Worker) -> Result<Table> {
        let table = worker.engine.lua().create_table()?;
        for (place, value) in self.values.iter().enumerate() {
            table.set(place + 1, value.as_str())?;
        }
        for (part, value) in &self.parts {
            table.set(part.as_str(), value.as_str())?;
        }
        Ok(table)
    }

    /// The state as query pairs of `name`, with `name=` for a state of none.
    fn query(&self, name: &str) -> Vec<(String, String)> {
        let mut pairs: Vec<(String, String)> = self
            .values
            .iter()
            .map(|value| (name.to_string(), value.clone()))
            .collect();
        for (part, value) in &self.parts {
            pairs.push((format!("{name}.{part}"), value.clone()));
        }
        if pairs.is_empty() {
            pairs.push((name.to_string(), String::new()));
        }
        pairs
    }

    /// One text of the whole state, which tells it from any other.
    pub fn text(&self) -> String {
        let mut text = self.values.join("\u{1f}");
        for (part, value) in &self.parts {
            text.push_str(&format!("\u{1e}{part}={value}"));
        }
        text
    }
}

fn text(value: &Value) -> Result<String> {
    Ok(match value {
        Value::String(text) => text.to_str()?.to_string(),
        Value::Integer(number) => number.to_string(),
        Value::Number(number) if number.fract() == 0.0 && number.abs() < 1e15 => format!("{}", *number as i64),
        Value::Number(number) => number.to_string(),
        Value::Boolean(true) => "1".to_string(),
        other => other.to_string()?,
    })
}

/// What a reader is told of an error in a control's functions.
fn said(error: mlua::Error) -> String {
    let message = hawk::script::message(&anyhow::Error::from(error));
    let message = message.lines().next().unwrap_or_default().to_string();
    message.strip_prefix("runtime error: ").unwrap_or(&message).to_string()
}

/// A param, read for a request, with its control drawn.
pub struct Control {
    pub name: String,
    pub label: String,
    /// Whether its `when` hides it, so that it is not drawn and its value is nil.
    pub hidden: bool,
    pub state: State,
    pub default: State,
    /// Why its state could not be read, or that it is required and has no value.
    pub error: Option<String>,
    /// Whether it is `required` and has no value, so the report's views wait for it.
    pub missing: bool,
    pub markup: Markup,
}

/// The params of a report, read in the order written, so that a param's options and
/// `when` see the values of those before it.
pub struct Params {
    pub controls: Vec<Control>,
    /// The values of the params by name, which datasets and views see.
    pub values: Table,
    /// Each param's state as one text, by name, which a cached run is matched on.
    pub texts: HashMap<String, String>,
    /// The tabs shown, by the name of their `tabs` view.
    pub tabs: Vec<(String, String)>,
}

impl Params {
    /// The query that gives these params again, without those left as their defaults.
    pub fn query(&self) -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        for control in self.controls.iter().filter(|control| !control.hidden) {
            if control.state != control.default {
                pairs.extend(control.state.query(&control.name));
            }
        }
        pairs.extend(self.tabs.iter().cloned());
        pairs
    }

    /// Whether every required param has a value.
    pub fn ready(&self) -> bool {
        !self.controls.iter().any(|control| control.missing)
    }
}

/// The param tables of `spec`, in the order written.
pub fn tables(spec: &Table) -> Result<Vec<Table>> {
    let mut tables = Vec::new();
    if let Some(list) = spec.get::<Option<Table>>("params")? {
        for table in list.sequence_values::<Table>() {
            let table = table.context("params is a list of param.<kind> { \"name\", ... }")?;
            if !table.get::<bool>("param")? {
                bail!("params is a list of param.<kind> {{ \"name\", ... }}");
            }
            let name = table.get::<String>(1)?;
            if !crate::report::named(&name) {
                bail!("param {name:?} is named with only letters, digits, _ and -");
            }
            tables.push(table);
        }
    }
    Ok(tables)
}

/// `query` with the event it asks for applied, and without the event's keys.
pub fn apply(worker: &Worker, tables: &[Table], query: &[(String, String)]) -> Result<Vec<(String, String)>> {
    let get = |key: &str| {
        query
            .iter()
            .rev()
            .find(|(given, _)| given == key)
            .map(|(_, text)| text.as_str())
    };
    let mut kept: Vec<(String, String)> = query.iter().filter(|(key, _)| !key.starts_with('_')).cloned().collect();
    let (Some(event), Some(target)) = (get("_event"), get("_target")) else {
        return Ok(kept);
    };
    if let Some(tab) = target.strip_prefix('~') {
        let shown: Vec<String> = serde_json::from_str(get("_state").unwrap_or("[]")).unwrap_or_default();
        kept.retain(|(key, _)| key != target);
        if let (true, Some(shown)) = (crate::report::named(tab), shown.first()) {
            kept.push((target.to_string(), shown.clone()));
        }
        return Ok(kept);
    }
    let table = tables
        .iter()
        .find(|table| table.get::<String>(1).ok().as_deref() == Some(target))
        .ok_or_else(|| anyhow!("there is no param {target:?}"))?;
    let state = match State::of(target, &kept) {
        Some(state) => state,
        None => default(table)?,
    };
    let next = match event {
        "pick" => {
            let pick: Function = table.get("pick")?;
            let value = get("_value").unwrap_or_default();
            let add = get("_add") == Some("1");
            State::read(&pick.call::<Value>((state.lua(worker)?, value, add, table.clone()))?)?
        }
        "brush" => {
            let brush = table
                .get::<Option<Function>>("brush")?
                .ok_or_else(|| anyhow!("param {target:?} cannot be set by dragging across a chart"))?;
            let (first, last) = (get("_from").unwrap_or_default(), get("_to").unwrap_or_default());
            if first.is_empty() {
                default(table)?
            } else {
                State::read(&brush.call::<Value>((state.lua(worker)?, first, last, table.clone()))?)?
            }
        }
        "set" => {
            let given: Json = serde_json::from_str(get("_state").unwrap_or("[]")).context("_state is JSON")?;
            State::json(&given)
        }
        "reset" => default(table)?,
        other => bail!("there is no event {other:?}"),
    };
    let prefix = format!("{target}.");
    kept.retain(|(key, _)| key != target && !key.starts_with(&prefix));
    kept.extend(next.query(target));
    Ok(kept)
}

fn default(table: &Table) -> Result<State> {
    State::read(&table.get::<Value>("default")?)
}

/// Reads each param from `query`, and draws its control.
pub fn read(worker: &Worker, report: &str, tables: &[Table], query: &[(String, String)]) -> Result<Params> {
    let lua = worker.engine.lua();
    let values = lua.create_table()?;
    let mut controls = Vec::new();
    let mut texts = HashMap::new();
    for table in tables {
        let name: String = table.get(1)?;
        let label = table
            .get::<Option<String>>("label")?
            .unwrap_or_else(|| crate::report::pretty(&name));
        let default = default(table).with_context(|| format!("the default of param {name:?}"))?;
        let state = State::of(&name, query).unwrap_or_else(|| default.clone());
        let mut control = Control {
            name: name.clone(),
            label,
            hidden: false,
            state,
            default,
            error: None,
            missing: false,
            markup: html! {},
        };
        if let Some(when) = table.get::<Option<Function>>("when")? {
            control.hidden = !when
                .call::<Value>(values.clone())
                .map_err(|error| anyhow!("{name}: {}", said(error)))?
                .as_boolean()
                .unwrap_or(true);
        }
        if control.hidden {
            texts.insert(name, String::new());
            controls.push(control);
            continue;
        }
        let state = control.state.lua(worker)?;
        let read: Function = table.get("read")?;
        match read.call::<Value>((state.clone(), table.clone(), values.clone())) {
            Ok(value) => {
                if value.is_nil() && table.get::<bool>("required")? {
                    control.missing = true;
                    control.error = Some(format!("Choose {}", control.label.to_lowercase()));
                }
                values.set(name.as_str(), value)?;
            }
            Err(error) => control.error = Some(said(error)),
        }
        texts.insert(name.clone(), control.state.text());
        let render: Function = table.get("render")?;
        let drawn = render
            .call::<Value>((worker.ui.clone(), state, table.clone(), values.clone()))
            .map_err(|error| anyhow!("{name}: {}", said(error)))?;
        let context = Drawing {
            report,
            name: &name,
            inputs: std::cell::Cell::new(false),
        };
        let markup = match drawn {
            Value::Table(drawn) => block(&context, &drawn).with_context(|| format!("param {name:?}"))?,
            other => bail!("{name}: render() gives a ui block, not {}", other.type_name()),
        };
        // A control drawn with no inputs, such as one of buttons alone, keeps its state in
        // hidden ones.
        let kept = (!context.inputs.get()).then(|| control.state.query(&name));
        control.markup = html! {
            (markup)
            @for (key, value) in kept.iter().flatten().filter(|(_, value)| !value.is_empty()) { input type="hidden" name=(key) value=(value); }
        };
        controls.push(control);
    }
    let mut tabs = Vec::new();
    for (key, text) in query {
        if let Some(tab) = key.strip_prefix('~') {
            if crate::report::named(tab) && !text.is_empty() {
                tabs.retain(|(known, _): &(String, String)| known != key);
                tabs.push((key.clone(), text.clone()));
            }
        }
    }
    Ok(Params {
        controls,
        values,
        texts,
        tabs,
    })
}

/// What a block is drawn for: the param it sets, of the report it belongs to.
struct Drawing<'a> {
    report: &'a str,
    name: &'a str,
    /// Whether a block drawn so far has inputs, which send the param's state back.
    inputs: std::cell::Cell<bool>,
}

impl Drawing<'_> {
    /// The name of the input of `part` of the param, or of its values.
    fn input(&self, block: &Table) -> Result<String> {
        Ok(match block.get::<Option<String>>("part")? {
            Some(part) => format!("{}.{part}", self.name),
            None => self.name.to_string(),
        })
    }

    /// Where a control with `source` finds the options whose text has `q`.
    fn source(&self) -> String {
        format!("/r/{}/options/{}", self.report, self.name)
    }
}

fn strings(block: &Table, key: &str) -> Result<Vec<String>> {
    let mut list = Vec::new();
    if let Some(table) = block.get::<Option<Table>>(key)? {
        for value in table.sequence_values::<Value>() {
            list.push(text(&value?)?);
        }
    }
    Ok(list)
}

fn optional(block: &Table, key: impl mlua::IntoLua) -> Result<Option<String>> {
    match block.get::<Value>(key)? {
        Value::Nil | Value::Boolean(false) => Ok(None),
        value => Ok(Some(text(&value)?)),
    }
}

/// The `options` of a block, as value and label pairs.
fn options(block: &Table) -> Result<Vec<(String, String)>> {
    let mut list = Vec::new();
    if let Some(table) = block.get::<Option<Table>>("options")? {
        for option in table.sequence_values::<Value>() {
            match option? {
                Value::Table(pair) => {
                    let value = text(&pair.get::<Value>(1)?)?;
                    let label = match pair.get::<Value>(2)? {
                        Value::Nil => value.clone(),
                        label => text(&label)?,
                    };
                    list.push((value, label));
                }
                value => {
                    let value = text(&value)?;
                    list.push((value.clone(), value));
                }
            }
        }
    }
    Ok(list)
}

/// The HTML of a ui block. NOTE: kept in step with `BLOCKS` in prelude.lua.
fn block(context: &Drawing, block: &Table) -> Result<Markup> {
    let kind = block
        .get::<Option<String>>("ui")?
        .ok_or_else(|| anyhow!("render() gives ui blocks, as ui.select {{ ... }}"))?;
    let name = context.input(block)?;
    let values = strings(block, "values")?;
    let chosen = |value: &str| values.iter().any(|given| given == value);
    if !matches!(kind.as_str(), "group" | "note" | "button") {
        context.inputs.set(true);
    }
    Ok(match kind.as_str() {
        "input" => {
            let kind = optional(block, "type")?.unwrap_or_else(|| "text".to_string());
            if !matches!(
                kind.as_str(),
                "text"
                    | "search"
                    | "number"
                    | "date"
                    | "month"
                    | "week"
                    | "time"
                    | "datetime-local"
                    | "email"
                    | "color"
            ) {
                bail!("ui.input has no type {kind:?}");
            }
            html! {
                input type=(kind) name=(name) value=[optional(block, "value")?] placeholder=[optional(block, "placeholder")?]
                    min=[optional(block, "min")?] max=[optional(block, "max")?] step=[optional(block, "step")?]
                    data-live[block.get::<bool>("live")?];
            }
        }
        "select" => {
            let multiple = block.get::<bool>("multiple")?;
            html! {
                select name=(name) multiple[multiple] {
                    @if let Some(blank) = optional(block, "blank")? { option value="" selected[values.is_empty()] { (blank) } }
                    @for (value, label) in options(block)? { option value=(value) selected[chosen(&value)] { (label) } }
                }
            }
        }
        "multi" => {
            let options = options(block)?;
            let mut shown = options.clone();
            for value in &values {
                if !shown.iter().any(|(known, _)| known == value) {
                    shown.push((value.clone(), value.clone()));
                }
            }
            let summary = match values.as_slice() {
                [] => optional(block, "blank")?.unwrap_or_else(|| "All".to_string()),
                [one] => shown
                    .iter()
                    .find(|(value, _)| value == one)
                    .map(|(_, label)| label.clone())
                    .unwrap_or_default(),
                many => format!("{} chosen", many.len()),
            };
            let source = block.get::<bool>("source")?.then(|| context.source());
            html! {
                details.multi data-name=(name) {
                    summary { (summary) }
                    div.pop {
                        input.filter type="search" placeholder="Search" data-source=[source];
                        div.acts {
                            button type="button" data-check="all" { "All" }
                            button type="button" data-check="none" { "None" }
                            button type="button" data-check="invert" { "Invert" }
                        }
                        div.list {
                            @for (value, label) in &shown {
                                label { input type="checkbox" name=(name) value=(value) checked[chosen(value)]; span { (label) } }
                            }
                        }
                    }
                }
            }
        }
        "buttons" | "radios" | "checks" => {
            let multiple = kind == "checks" || block.get::<bool>("multiple")?;
            let input = if multiple { "checkbox" } else { "radio" };
            let class = if kind == "buttons" { "buttons" } else { "choices" };
            html! {
                div class=(class) role=(if multiple { "group" } else { "radiogroup" }) {
                    @if let (Some(blank), false) = (optional(block, "blank")?, multiple) {
                        label { input type=(input) name=(name) value="" checked[values.is_empty()]; span { (blank) } }
                    }
                    @for (value, label) in options(block)? {
                        label { input type=(input) name=(name) value=(value) checked[chosen(&value)]; span { (label) } }
                    }
                }
            }
        }
        "toggle" => html! {
            label.toggle {
                input type="checkbox" name=(name) value="1" checked[block.get::<bool>("checked")?];
                span { (optional(block, "text")?.unwrap_or_default()) }
            }
        },
        "slider" => html! {
            span.slider {
                input type="range" name=(name) value=[optional(block, "value")?] min=[optional(block, "min")?] max=[optional(block, "max")?] step=[optional(block, "step")?];
                output {}
            }
        },
        "range" => {
            let (min, max) = (
                optional(block, "min")?.unwrap_or_default(),
                optional(block, "max")?.unwrap_or_default(),
            );
            let low = values.first().cloned().unwrap_or_else(|| min.clone());
            let high = values.get(1).cloned().unwrap_or_else(|| max.clone());
            let step = optional(block, "step")?;
            html! {
                span.range data-unset[values.is_empty()] {
                    span.tracks {
                        input type="range" name=(name) value=(low) min=(min) max=(max) step=[step.as_deref()] disabled[values.is_empty()];
                        input type="range" name=(name) value=(high) min=(min) max=(max) step=[step.as_deref()] disabled[values.is_empty()];
                    }
                    output {}
                }
            }
        }
        "tags" => {
            let options = options(block)?;
            let label = |value: &str| {
                options
                    .iter()
                    .find(|(known, _)| known == value)
                    .map(|(_, label)| label.clone())
                    .unwrap_or_else(|| value.to_string())
            };
            let list = format!("{}-{}", context.name, "tags");
            let source = block.get::<bool>("source")?.then(|| context.source());
            html! {
                span.tags data-name=(name) {
                    @for value in &values {
                        span.tag { input type="hidden" name=(name) value=(value); (label(value)) button type="button" aria-label="Remove" { "×" } }
                    }
                    input.entry type="text" list=(list) placeholder=(optional(block, "placeholder")?.unwrap_or_else(|| "Add…".to_string())) data-source=[source];
                    datalist id=(list) { @for (value, label) in &options { option value=(value) { (label) } } }
                }
            }
        }
        "textarea" => html! {
            textarea name=(name) rows=[optional(block, "rows")?] placeholder=[optional(block, "placeholder")?] { (optional(block, "value")?.unwrap_or_default()) }
        },
        "tree" => {
            let nodes = block.get::<Option<Table>>("nodes")?;
            let summary = match values.len() {
                0 => "All".to_string(),
                1 => values[0].clone(),
                many => format!("{many} chosen"),
            };
            html! {
                details.multi.tree data-name=(name) {
                    summary { (summary) }
                    div.pop { @if let Some(nodes) = nodes { (tree(&name, &nodes, &values, 0)?) } }
                }
            }
        }
        "group" => {
            let mut parts = Vec::new();
            for child in block.sequence_values::<Table>() {
                parts.push(self::block(context, &child?)?);
            }
            html! { span.group { @for part in parts { (part) } } }
        }
        "note" => html! { span.aside { (optional(block, "text")?.or(optional(block, 1)?).unwrap_or_default()) } },
        "button" => {
            let state = State::read(&block.get::<Value>("state")?)?;
            let mut given: Vec<Json> = state.values.iter().map(|value| json!(value)).collect();
            if !state.parts.is_empty() {
                let parts: serde_json::Map<String, Json> = state
                    .parts
                    .iter()
                    .map(|(part, value)| (part.clone(), json!(value)))
                    .collect();
                given = vec![Json::Object(parts)];
            }
            html! {
                button.set type="button" data-target=(context.name) data-state=(Json::Array(given).to_string()) aria-pressed=[block.get::<bool>("pressed")?.then_some("true")] {
                    (optional(block, "text")?.or(optional(block, 1)?).unwrap_or_default())
                }
            }
        }
        "widget" => {
            let widget = optional(block, "name")?
                .ok_or_else(|| anyhow!("ui.widget names its widget, as ui.widget {{ name = \"stars\" }}"))?;
            if !widget.chars().all(|c| c.is_ascii_lowercase() || c == '-') || widget.is_empty() {
                bail!("a widget is named with only lowercase letters and -");
            }
            let props = match block.get::<Value>("props")? {
                Value::Nil => Json::Null,
                value => crate::report::json(&value)?,
            };
            html! {
                (maud::PreEscaped(format!("<eagle-{widget}")))
                    (maud::PreEscaped(format!(" data-name=\"{}\" data-values=\"{}\" data-props=\"{}\">", escape(&name), escape(&json!(values).to_string()), escape(&props.to_string()))))
                @for value in &values { input type="hidden" name=(name) value=(value); }
                (maud::PreEscaped(format!("</eagle-{widget}>")))
            }
        }
        other => bail!("there is no ui.{other}"),
    })
}

fn escape(text: &str) -> String {
    maud::html! { (text) }.into_string().replace('"', "&quot;")
}

/// The nodes of a tree, each `{ value, label, children = { ... } }`, as nested lists of
/// boxes to tick.
fn tree(name: &str, nodes: &Table, values: &[String], depth: usize) -> Result<Markup> {
    if depth > 32 {
        bail!("a tree is at most 32 deep");
    }
    let mut items = Vec::new();
    for node in nodes.sequence_values::<Table>() {
        let node = node?;
        let either = |key: &str, place: usize| -> Result<Value> {
            Ok(match node.get::<Value>(key)? {
                Value::Nil => node.get::<Value>(place)?,
                value => value,
            })
        };
        let value = match either("value", 1)? {
            Value::Nil => bail!("a node of a tree has a value, as {{ \"EMEA\", children = {{ ... }} }}"),
            value => text(&value)?,
        };
        let label = match either("label", 2)? {
            Value::Nil => value.clone(),
            label => text(&label)?,
        };
        let children = match node.get::<Option<Table>>("children")? {
            Some(children) => Some(tree(name, &children, values, depth + 1)?),
            None => None,
        };
        let checked = values.contains(&value);
        items.push(html! {
            li {
                label { input type="checkbox" name=(name) value=(value) checked[checked]; span { (label) } }
                @if let Some(children) = children { (children) }
            }
        });
    }
    Ok(html! { ul { @for item in items { (item) } } })
}

/// The options of the param `name` whose labels have `q`, as JSON pairs, for a control
/// whose options come as its reader types.
pub fn choices(worker: &Worker, tables: &[Table], query: &[(String, String)], name: &str, q: &str) -> Result<Json> {
    let table = tables
        .iter()
        .find(|table| table.get::<String>(1).ok().as_deref() == Some(name))
        .ok_or_else(|| anyhow!("there is no param {name:?}"))?;
    let place = tables.iter().position(|known| known == table).unwrap_or(0);
    let params = read(worker, "", &tables[..place], query)?;
    let list: Table = worker.choices.call((table.clone(), params.values, q))?;
    let mut pairs = Vec::new();
    for pair in list.sequence_values::<Table>().take(100) {
        let pair = pair?;
        pairs.push(json!([pair.get::<String>(1)?, pair.get::<String>(2)?]));
    }
    Ok(Json::Array(pairs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn a_state_has_values_and_parts_and_an_empty_text_is_no_value() {
        let given = query(&[
            ("when", "custom"),
            ("when.from", "2026-01-01"),
            ("region", ""),
            ("when.to", ""),
        ]);
        let when = State::of("when", &given).unwrap();
        assert_eq!(when.values, vec!["custom"]);
        assert_eq!(when.parts, vec![("from".to_string(), "2026-01-01".to_string())]);
        assert_eq!(State::of("region", &given), Some(State::default()));
        assert_eq!(State::of("channel", &given), None);
    }

    #[test]
    fn a_state_of_none_is_written_as_an_empty_value() {
        assert_eq!(State::default().query("region"), query(&[("region", "")]));
        let state = State {
            values: vec!["custom".to_string()],
            parts: vec![("from".to_string(), "2026-01-01".to_string())],
        };
        assert_eq!(
            state.query("when"),
            query(&[("when", "custom"), ("when.from", "2026-01-01")])
        );
    }

    #[test]
    fn a_button_gives_its_state_as_json() {
        let state = State::json(&serde_json::json!(["EMEA", { "from": "2026-01-01" }]));
        assert_eq!(state.values, vec!["EMEA"]);
        assert_eq!(state.parts, vec![("from".to_string(), "2026-01-01".to_string())]);
    }
}
