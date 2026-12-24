//! Runs a report's datasets for the params of a request, each at most once, within its
//! limits, and keeps their rows in a cache that later requests share.
//!
//!   dataset   a function of the params in a report's `data` that gives a stream:
//!             `by_region = function(p) ... end`, or with options,
//!             `dataset { function(p) ... end, cache = "5m", timeout = "10s", rows = 5000 }`
//!   texts     each param's state as one text, by name, which a cached run is matched on
//!   reads     the params a run of a dataset read, which are all that its rows depend on;
//!             a run of `by_region` that read only `from` is reused whatever `region` is
//!   cache     rows by report, dataset and the texts of the params the run read, until
//!             their `cache` time passes
//!
//! NOTE: a dataset is assumed to depend on nothing but its file, the params it reads and
//! its sources, whose changes the `cache` time bounds.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use hawk::script::embed::Limits;
use mlua::{Function, Table, Value};
use serde_json::{Map, Value as Json};

use crate::pool::Worker;

/// The most memory a run's Lua may use beyond what it used before.
const MEMORY: usize = 512 << 20;

/// How many runs of one dataset the cache keeps, for different params.
const RUNS: usize = 32;

/// How many datasets the cache keeps runs of.
const DATASETS: usize = 2000;

pub struct Dataset {
    pub name: String,
    pub function: Function,
    /// How long its rows are reused, or `None` to run it for every request.
    pub cache: Option<Duration>,
    pub timeout: Duration,
    /// The most rows a page is given.
    pub rows: u64,
}

pub struct Rows {
    /// Each name that a row has, in the order first seen.
    pub columns: Vec<String>,
    pub rows: Vec<Map<String, Json>>,
    /// Whether the dataset gave more rows than a page is given.
    pub cut: bool,
}

/// The defaults of a report's datasets, which its `cache`, `timeout` and `rows` set.
#[derive(Clone, Copy)]
pub struct Defaults {
    pub cache: Option<Duration>,
    pub timeout: Duration,
    pub rows: u64,
}

impl Default for Defaults {
    fn default() -> Self {
        Defaults {
            cache: Some(Duration::from_secs(60)),
            timeout: Duration::from_secs(30),
            rows: 1000,
        }
    }
}

impl Defaults {
    /// The defaults of a report, from the options of its spec.
    pub fn of(spec: &Table) -> Result<Defaults> {
        let mut defaults = Defaults::default();
        defaults.set(spec)?;
        Ok(defaults)
    }

    fn set(&mut self, options: &Table) -> Result<()> {
        match options.get::<Value>("cache")? {
            Value::Nil => {}
            Value::Boolean(false) => self.cache = None,
            value => self.cache = Some(duration(&value).context("cache")?),
        }
        if let value @ (Value::Integer(_) | Value::Number(_) | Value::String(_)) = options.get::<Value>("timeout")? {
            self.timeout = duration(&value).context("timeout")?;
        }
        if let Some(rows) = options.get::<Option<u64>>("rows")? {
            self.rows = rows;
        }
        Ok(())
    }
}

/// The datasets in a spec's `data`, in the order written: a function is the one dataset
/// `data`, and a table has them by name.
pub fn datasets(spec: &Table, defaults: Defaults) -> Result<Vec<Dataset>> {
    let wanted = "a report has data = function(params) ... end, or a table of such functions by name";
    let mut datasets = Vec::new();
    match spec.get::<Value>("data")? {
        Value::Nil => {}
        Value::Function(function) => datasets.push(Dataset {
            name: "data".to_string(),
            function,
            cache: defaults.cache,
            timeout: defaults.timeout,
            rows: defaults.rows,
        }),
        Value::Table(table) => {
            for pair in table.pairs::<String, Value>() {
                let (name, value) = pair?;
                if !crate::report::named(&name) {
                    bail!("data {name:?} is named with only letters, digits, _ and -");
                }
                let mut options = defaults;
                let function = match value {
                    Value::Function(function) => function,
                    Value::Table(table) if table.get::<bool>("dataset")? => {
                        options.set(&table).with_context(|| format!("data {name:?}"))?;
                        table
                            .get::<Option<Function>>(1)?
                            .ok_or_else(|| anyhow!("data {name:?} is dataset {{ function(p) ... end }}"))?
                    }
                    other => bail!("data {name:?} is a function(params) ... end, not {}", other.type_name()),
                };
                datasets.push(Dataset {
                    name,
                    function,
                    cache: options.cache,
                    timeout: options.timeout,
                    rows: options.rows,
                });
            }
        }
        _ => bail!("{wanted}"),
    }
    Ok(datasets)
}

/// A length of time: a number of seconds, or text such as "30s", "5m", "1h" or "2d".
pub fn duration(value: &Value) -> Result<Duration> {
    let seconds = match value {
        Value::Integer(seconds) => *seconds as f64,
        Value::Number(seconds) => *seconds,
        Value::String(text) => {
            let text = text.to_str()?.trim().to_string();
            let split = text.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(text.len());
            let (number, unit) = text.split_at(split);
            let number: f64 = number
                .trim()
                .parse()
                .map_err(|_| anyhow!("{text:?} is not a length of time, such as \"30s\" or \"5m\""))?;
            let unit = match unit {
                "" | "s" => 1.0,
                "ms" => 0.001,
                "m" => 60.0,
                "h" => 3600.0,
                "d" => 86400.0,
                _ => bail!("{text:?} is not a length of time, such as \"30s\" or \"5m\""),
            };
            number * unit
        }
        other => bail!(
            "a length of time is a number of seconds or text such as \"5m\", not {}",
            other.type_name()
        ),
    };
    if !(seconds.is_finite() && seconds >= 0.0) {
        bail!("a length of time is not negative");
    }
    Ok(Duration::from_secs_f64(seconds))
}

struct Run {
    /// The texts of the params the run read, or of them all if it read them all.
    reads: Vec<(String, String)>,
    rows: Arc<Rows>,
    made: Instant,
    kept: Duration,
}

/// Runs of datasets that requests share, by report and dataset.
#[derive(Default)]
pub struct Cache {
    runs: Mutex<HashMap<String, Vec<Run>>>,
}

impl Cache {
    /// The rows of a run of `dataset` that has not expired and read the params as `texts`
    /// has them.
    fn get(&self, dataset: &str, texts: &HashMap<String, String>) -> Option<Arc<Rows>> {
        let runs = self.runs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = Instant::now();
        runs.get(dataset)?.iter().find_map(|run| {
            let fresh = now.duration_since(run.made) < run.kept;
            let same = run.reads.iter().all(|(name, text)| texts.get(name) == Some(text));
            (fresh && same).then(|| run.rows.clone())
        })
    }

    fn put(&self, dataset: &str, reads: Vec<(String, String)>, rows: Arc<Rows>, kept: Duration) {
        let mut runs = self.runs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = Instant::now();
        if runs.len() >= DATASETS && !runs.contains_key(dataset) {
            runs.retain(|_, kept| kept.iter().any(|run| now.duration_since(run.made) < run.kept));
            if runs.len() >= DATASETS {
                let oldest = runs
                    .iter()
                    .min_by_key(|(_, kept)| kept.iter().map(|run| run.made).max())
                    .map(|(name, _)| name.clone());
                if let Some(oldest) = oldest {
                    runs.remove(&oldest);
                }
            }
        }
        let kept_runs = runs.entry(dataset.to_string()).or_default();
        kept_runs.retain(|run| now.duration_since(run.made) < run.kept);
        if kept_runs.len() >= RUNS {
            kept_runs.remove(0);
        }
        kept_runs.push(Run {
            reads,
            rows,
            made: now,
            kept,
        });
    }

    /// Forgets every run, as when a report's files change.
    pub fn clear(&self) {
        self.runs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }
}

/// The most leaves a pivot adds up.
const LEAVES: u64 = 100_000;

/// The datasets of one request, run when first asked for.
pub struct Data<'a> {
    worker: &'a Worker,
    datasets: &'a [Dataset],
    /// The values of the params, which datasets see through `Worker::proxy`.
    values: Table,
    texts: &'a HashMap<String, String>,
    cache: &'a Cache,
    /// What tells this report's runs from another's, and from those of its earlier files.
    key: String,
    /// The rows of each run so far, by the name of its dataset and what it was asked.
    ran: RefCell<HashMap<String, Result<Arc<Rows>, String>>>,
}

/// What is asked of a dataset beyond its first rows.
struct Ask<'b> {
    /// What tells this ask from others of the dataset in the cache, or `None` to run it
    /// every time.
    tag: Option<String>,
    shown: Option<u64>,
    /// A row the dataset is given after the params, for a detail.
    row: Option<&'b Map<String, Json>>,
    /// What is made of the stream the dataset gives.
    then: Option<&'b dyn Fn(Value) -> mlua::Result<Value>>,
}

impl<'a> Data<'a> {
    pub fn new(
        worker: &'a Worker,
        datasets: &'a [Dataset],
        values: Table,
        texts: &'a HashMap<String, String>,
        cache: &'a Cache,
        key: String,
    ) -> Data<'a> {
        Data {
            worker,
            datasets,
            values,
            texts,
            cache,
            key,
            ran: RefCell::default(),
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.datasets.iter().map(|dataset| dataset.name.as_str())
    }

    /// The rows of the dataset `name`, or what the reader is told of why there are none.
    pub fn rows(&self, name: &str) -> Result<Arc<Rows>, String> {
        self.ask(
            name,
            Ask {
                tag: Some(String::new()),
                shown: None,
                row: None,
                then: None,
            },
        )
    }

    /// The leaves of a pivot of the dataset `name`, grouped by `by` with the parts of
    /// `measures`; see `leaves()` in prelude.lua.
    pub fn leaves(&self, name: &str, by: &[String], measures: &[(String, &str)]) -> Result<Arc<Rows>, String> {
        let tag = format!("pivot\u{0}{by:?}\u{0}{measures:?}");
        let then = |stream: Value| -> mlua::Result<Value> {
            let lua = self.worker.engine.lua();
            let by = lua.create_sequence_from(by.iter().map(String::as_str))?;
            let list = lua.create_table()?;
            for (column, how) in measures {
                list.push(lua.create_sequence_from([column.as_str(), *how])?)?;
            }
            self.worker.leaves.call((stream, by, list))
        };
        let leaves = self.ask(
            name,
            Ask {
                tag: Some(tag),
                shown: Some(LEAVES),
                row: None,
                then: Some(&then),
            },
        )?;
        if leaves.cut {
            return Err(format!(
                "a pivot adds up at most {LEAVES} cells; group by fewer columns, or filter the data"
            ));
        }
        Ok(leaves)
    }

    /// The rows of the dataset `name` given `row` after the params, as a detail of it.
    pub fn detail(&self, name: &str, row: &Map<String, Json>) -> Result<Arc<Rows>, String> {
        self.ask(
            name,
            Ask {
                tag: None,
                shown: None,
                row: Some(row),
                then: None,
            },
        )
    }

    /// The names of the datasets whose rows have been asked for, with whether they gave
    /// more rows than a page is given.
    pub fn ran(&self) -> Vec<(String, bool)> {
        let ran = self.ran.borrow();
        self.names()
            .filter_map(|name| {
                let rows = ran.get(&format!("{name}\u{0}"))?;
                Some((name.to_string(), rows.as_ref().is_ok_and(|rows| rows.cut)))
            })
            .collect()
    }

    fn dataset(&self, name: &str) -> Result<&Dataset> {
        self.datasets
            .iter()
            .find(|dataset| dataset.name == name)
            .ok_or_else(|| anyhow!("there is no data {name:?}"))
    }

    fn ask(&self, name: &str, ask: Ask) -> Result<Arc<Rows>, String> {
        let memo = ask.tag.as_ref().map(|tag| format!("{name}\u{0}{tag}"));
        if let Some(ran) = memo.as_ref().and_then(|memo| self.ran.borrow().get(memo).cloned()) {
            return ran;
        }
        let ran = self.run(name, &ask).map_err(|error| hawk::script::message(&error));
        if let Some(memo) = memo {
            self.ran.borrow_mut().insert(memo, ran.clone());
        }
        ran
    }

    fn run(&self, name: &str, ask: &Ask) -> Result<Arc<Rows>> {
        let dataset = self.dataset(name)?;
        let cached = dataset.cache.zip(ask.tag.as_ref());
        let key = format!("{}\u{0}{name}\u{0}{}", self.key, ask.tag.as_deref().unwrap_or_default());
        if cached.is_some() {
            if let Some(rows) = self.cache.get(&key, self.texts) {
                return Ok(rows);
            }
        }
        let reads = Rc::new(RefCell::new(Some(Vec::<String>::new())));
        let shown = ask.shown.unwrap_or(dataset.rows);
        let limits = Limits {
            timeout: dataset.timeout,
            memory: MEMORY,
        };
        let rows = self.worker.engine.limited(limits, || {
            let params = self.params(&reads)?;
            let mut returned: Value = match ask.row {
                Some(row) => dataset.function.call((params, self.row(row)?))?,
                None => dataset.function.call(params)?,
            };
            if let Some(then) = ask.then {
                returned = then(returned)?;
            }
            let stream = self.stream_of(name, &returned)?;
            rows(stream.head(shown + 1).collect()?, shown)
        });
        let rows = Arc::new(rows.with_context(|| format!("data {name:?}"))?);
        if let Some((kept, _)) = cached {
            let names = reads
                .borrow()
                .clone()
                .unwrap_or_else(|| self.texts.keys().cloned().collect());
            let reads = names
                .into_iter()
                .map(|name| {
                    let text = self.texts.get(&name).cloned().unwrap_or_default();
                    (name, text)
                })
                .collect();
            self.cache.put(&key, reads, rows.clone(), kept);
        }
        Ok(rows)
    }

    /// `row` as a Lua table of its columns.
    fn row(&self, row: &Map<String, Json>) -> Result<Table> {
        let lua = self.worker.engine.lua();
        let table = lua.create_table()?;
        for (column, value) in row {
            let value = match value {
                Json::Null => Value::Nil,
                Json::Bool(value) => Value::Boolean(*value),
                Json::Number(number) => match number.as_i64() {
                    Some(integer) => Value::Integer(integer),
                    None => Value::Number(number.as_f64().unwrap_or_default()),
                },
                Json::String(text) => Value::String(lua.create_string(text)?),
                other => Value::String(lua.create_string(other.to_string())?),
            };
            table.set(column.as_str(), value)?;
        }
        Ok(table)
    }

    /// The params as the dataset sees them, which add each name it reads to `reads`, or
    /// set it to `None` once it reads them all.
    fn params(&self, reads: &Rc<RefCell<Option<Vec<String>>>>) -> Result<Table> {
        let lua = self.worker.engine.lua();
        let reads = reads.clone();
        let read = lua.create_function(move |_, name: Option<String>| {
            let mut reads = reads.borrow_mut();
            match (name, reads.as_mut()) {
                (Some(name), Some(names)) if !names.contains(&name) => names.push(name),
                (None, _) => *reads = None,
                _ => {}
            }
            Ok(())
        })?;
        Ok(self.worker.proxy.call((self.values.clone(), read))?)
    }

    fn stream_of(&self, name: &str, value: &Value) -> Result<hawk::stream::Stream> {
        self.worker
            .engine
            .stream(value)?
            .ok_or_else(|| anyhow!("data {name:?} gives a stream, not {}", value.type_name()))
    }

    /// Every row of the dataset `name`, as a stream, which its limits do not bound.
    pub fn stream(&self, name: &str) -> Result<hawk::stream::Stream> {
        let dataset = self.dataset(name)?;
        let reads = Rc::new(RefCell::new(None));
        let returned: Value = dataset.function.call(self.params(&reads)?)?;
        self.stream_of(name, &returned)
    }
}

/// `collected` as JSON objects, the first `shown` of them.
pub fn rows(collected: Vec<hawk::value::Value<'static>>, shown: u64) -> Result<Rows> {
    let mut rows = Vec::new();
    let mut columns: Vec<String> = Vec::new();
    for row in collected {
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
    let cut = rows.len() as u64 > shown;
    rows.truncate(shown as usize);
    Ok(Rows { columns, rows, cut })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lua: &mlua::Lua, text: &str) -> Value {
        Value::String(lua.create_string(text).unwrap())
    }

    #[test]
    fn a_length_of_time_is_seconds_or_text_with_a_unit() {
        let lua = mlua::Lua::new();
        assert_eq!(duration(&Value::Integer(90)).unwrap(), Duration::from_secs(90));
        assert_eq!(duration(&text(&lua, "5m")).unwrap(), Duration::from_secs(300));
        assert_eq!(duration(&text(&lua, "1.5h")).unwrap(), Duration::from_secs(5400));
        assert_eq!(duration(&text(&lua, "250ms")).unwrap(), Duration::from_millis(250));
        assert!(duration(&text(&lua, "soon")).is_err());
        assert!(duration(&Value::Integer(-1)).is_err());
    }

    fn rows(cut: bool) -> Arc<Rows> {
        Arc::new(Rows {
            columns: Vec::new(),
            rows: Vec::new(),
            cut,
        })
    }

    fn texts(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect()
    }

    #[test]
    fn a_run_is_reused_while_the_params_it_read_are_the_same() {
        let cache = Cache::default();
        let reads = vec![("region".to_string(), "uk".to_string())];
        cache.put("sales\0by_region", reads, rows(true), Duration::from_secs(60));
        assert!(cache
            .get("sales\0by_region", &texts(&[("region", "uk"), ("when", "ytd")]))
            .is_some_and(|rows| rows.cut));
        assert!(cache.get("sales\0by_region", &texts(&[("region", "fr")])).is_none());
        assert!(cache.get("sales\0by_week", &texts(&[("region", "uk")])).is_none());
        cache.clear();
        assert!(cache.get("sales\0by_region", &texts(&[("region", "uk")])).is_none());
    }

    #[test]
    fn a_run_is_forgotten_once_its_time_passes() {
        let cache = Cache::default();
        cache.put("sales\0totals", Vec::new(), rows(false), Duration::ZERO);
        assert!(cache.get("sales\0totals", &texts(&[])).is_none());
    }
}
