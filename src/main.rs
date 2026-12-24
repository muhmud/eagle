//! eagle serves the reports in a directory, each a Lua file that hawk runs; see
//! `report.rs` for what a file holds.
//!
//!   GET /                                the list of reports
//!   GET /r/{name}?param=...              a report's page, or with `x-eagle: partial`
//!                                        its controls and views alone, for eagle.js
//!   GET /r/{name}/{data}.{ext}           every row of a dataset, as CSV, JSON or Parquet
//!   GET /r/{name}/rows/{data}            the rows of a dataset that a page is given,
//!                                        as a grid for the drawer
//!   GET /r/{name}/detail/{data}?_row=    the rows of a detail dataset for a row, as a grid
//!   GET /r/{name}/options/{param}?q=     the options of a param that have `q`, as JSON
//!   GET /assets/{file}                   the files every page loads; see `assets.rs`
//!   GET /widgets/{name}.js               a widget of the `--widgets` directory
//!   GET /_dev                            with `--dev`, an event each time a file of the
//!                                        reports changes, which reloads open pages

mod assets;
mod control;
mod data;
mod format;
mod page;
mod pivot;
mod pool;
mod report;

use std::convert::Infallible;
use std::path::{Path as FilePath, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{bail, Context, Result};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use clap::{Parser, Subcommand};
use futures_util::{Stream, StreamExt};
use serde_json::{json, Map, Value as Json};

use crate::data::{Cache, Data};
use crate::page::{Drawn, Shell};
use crate::pool::{Pool, Worker};
use crate::report::Loaded;

#[derive(Parser)]
#[command(version, about = "Serve reports on your data, written in Lua and run by hawk")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the reports of a directory.
    Serve {
        /// The directory of report files, each NAME.lua. eagle runs in it, so a report
        /// reads files by paths relative to it.
        dir: PathBuf,
        /// Where to listen.
        #[arg(long, default_value = "127.0.0.1:8080")]
        listen: String,
        /// How many reports run at once, each on a thread with its own Lua.
        #[arg(long, default_value_t = 4)]
        threads: usize,
        /// Reload open pages, and forget cached data, when a file in the directory
        /// changes.
        #[arg(long)]
        dev: bool,
        /// A directory of widgets, each NAME.js defining the element <eagle-NAME>,
        /// which a control draws with ui.widget { name = "NAME" }. Each page runs
        /// them, so name only a directory whose scripts you trust.
        #[arg(long)]
        widgets: Option<PathBuf>,
    },
    /// Check that each report of a directory loads, and with --run that its data runs
    /// and its views draw, for the default params.
    Check {
        dir: PathBuf,
        /// Run each report's datasets and draw its views.
        #[arg(long)]
        run: bool,
        /// Write what was found as JSON.
        #[arg(long)]
        json: bool,
    },
}

struct Eagle {
    dir: PathBuf,
    pool: Pool,
    cache: Arc<Cache>,
    shell: Shell,
    widgets: Vec<(String, Vec<u8>)>,
    changes: tokio::sync::watch::Receiver<u64>,
}

type Shared = State<Arc<Eagle>>;

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Serve {
            dir,
            listen,
            threads,
            dev,
            widgets,
        } => serve(dir, listen, threads, dev, widgets),
        Command::Check { dir, run, json } => {
            std::env::set_current_dir(&dir).with_context(|| format!("cannot check {}", dir.display()))?;
            match check(run, json)? {
                true => Ok(()),
                false => std::process::exit(1),
            }
        }
    }
}

#[tokio::main]
async fn serve(dir: PathBuf, listen: String, threads: usize, dev: bool, widgets: Option<PathBuf>) -> Result<()> {
    let widgets = match &widgets {
        Some(widgets) => assets::widgets(&std::path::absolute(widgets)?)?,
        None => Vec::new(),
    };
    std::env::set_current_dir(&dir).with_context(|| format!("cannot serve {}", dir.display()))?;
    let (changed, changes) = tokio::sync::watch::channel(0u64);
    let eagle = Arc::new(Eagle {
        dir: PathBuf::from("."),
        pool: Pool::new(threads.max(1))?,
        cache: Arc::default(),
        shell: Shell {
            dev,
            widgets: widgets.iter().map(|(name, _)| name.clone()).collect(),
        },
        widgets,
        changes,
    });
    if dev {
        tokio::spawn(watch(eagle.clone(), changed));
    }
    let app = Router::new()
        .route("/", get(index))
        .route("/r/{name}", get(show))
        .route("/r/{name}/{file}", get(download))
        .route("/r/{name}/rows/{data}", get(rows))
        .route("/r/{name}/detail/{data}", get(detail))
        .route("/r/{name}/options/{param}", get(options))
        .route("/assets/{file}", get(asset))
        .route("/widgets/{file}", get(widget))
        .route("/_dev", get(events))
        .route("/favicon.ico", get(|| async { StatusCode::NO_CONTENT }))
        .with_state(eagle);
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    eprintln!("eagle: serving http://{}", listener.local_addr()?);
    axum::serve(listener, app).await?;
    Ok(())
}

/// The latest time a file in `dir` changed, and how many files it has.
fn stamp(dir: &FilePath) -> (SystemTime, usize) {
    let mut latest = SystemTime::UNIX_EPOCH;
    let mut count = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) {
                latest = latest.max(modified);
                count += 1;
            }
        }
    }
    (latest, count)
}

/// Each half second, sees whether a file of the reports has changed, and if so forgets
/// the cached data and tells the open pages.
async fn watch(eagle: Arc<Eagle>, changed: tokio::sync::watch::Sender<u64>) {
    let mut last = stamp(&eagle.dir);
    let mut changes = 0;
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let now = stamp(&eagle.dir);
        if now != last {
            last = now;
            changes += 1;
            eagle.cache.clear();
            let _ = changed.send(changes);
        }
    }
}

async fn events(State(eagle): Shared) -> Response {
    if !eagle.shell.dev {
        return (StatusCode::NOT_FOUND, "eagle serves /_dev with --dev").into_response();
    }
    let changes = tokio_stream::wrappers::WatchStream::from_changes(eagle.changes.clone());
    let stream: std::pin::Pin<Box<dyn Stream<Item = Result<Event, Infallible>> + Send>> =
        Box::pin(changes.map(|change| Ok(Event::default().event("change").data(change.to_string()))));
    Sse::new(stream).keep_alive(KeepAlive::default()).into_response()
}

async fn index(State(eagle): Shared) -> Response {
    let dir = eagle.dir.clone();
    let listed = eagle
        .pool
        .run(move |worker| -> Result<Vec<page::Listed>> {
            let mut reports = Vec::new();
            for name in report::names(&dir)? {
                let title = report::file(&dir, &name)
                    .and_then(|path| report::load(worker, &name, &path, &[]))
                    .map(|loaded| (loaded.report.title, loaded.report.description))
                    .map_err(|error| hawk::script::message(&error));
                reports.push((name, title));
            }
            Ok(reports)
        })
        .await;
    match listed.and_then(|listed| listed) {
        Ok(reports) => Html(page::index(&eagle.shell, &reports)).into_response(),
        Err(error) => failure(&eagle.shell, "Reports", &error),
    }
}

/// The colours of `column`, if it is the name of a param, in the order of its options.
fn domain(worker: &Worker, loaded: &Loaded, column: &str) -> Option<Vec<String>> {
    let table = loaded
        .tables
        .iter()
        .find(|table| table.get::<String>(1).ok().as_deref() == Some(column))?;
    let list: mlua::Table = worker
        .choices
        .call((table.clone(), loaded.params.values.clone(), ""))
        .ok()?;
    let values: Vec<String> = list
        .sequence_values::<mlua::Table>()
        .filter_map(|pair| pair.ok()?.get::<String>(1).ok())
        .collect();
    (!values.is_empty()).then_some(values)
}

/// Runs `draw` with the report `name` loaded for `query`, and its data.
async fn with_report<T: Send + 'static>(
    eagle: &Arc<Eagle>,
    name: &str,
    query: Vec<(String, String)>,
    draw: impl FnOnce(&Worker, &Loaded, &Data) -> Result<T> + Send + 'static,
) -> Result<T> {
    let path = report::file(&eagle.dir, name)?;
    let cache = eagle.cache.clone();
    let name = name.to_string();
    eagle
        .pool
        .run(move |worker| {
            let loaded = report::load(worker, &name, &path, &query)?;
            let data = Data::new(
                worker,
                &loaded.datasets,
                loaded.params.values.clone(),
                &loaded.params.texts,
                &cache,
                loaded.key.clone(),
            );
            draw(worker, &loaded, &data)
        })
        .await?
}

async fn show(
    State(eagle): Shared,
    Path(name): Path<String>,
    Query(query): Query<Vec<(String, String)>>,
    headers: HeaderMap,
) -> Response {
    let partial = headers.get("x-eagle").is_some_and(|value| value == "partial");
    let event = query.iter().any(|(key, _)| key == "_event");
    let shell = eagle.shell.clone();
    let drawn = with_report(&eagle, &name, query, move |worker, loaded, data| {
        let domain = |column: &str| domain(worker, loaded, column);
        let drawn = Drawn {
            loaded,
            data,
            domain: &domain,
        };
        let url = loaded.url();
        if event && !partial {
            return Ok((String::new(), url));
        }
        Ok((
            if partial {
                page::partial(&drawn)
            } else {
                page::report(&shell, &drawn)
            },
            url,
        ))
    })
    .await;
    match drawn {
        Ok((_, url)) if event && !partial => Redirect::to(&url).into_response(),
        Ok((html, url)) => ([("x-eagle-url", url)], Html(html)).into_response(),
        Err(error) if partial => {
            let message = hawk::script::message(&error);
            Html(maud::html! { div #views { div.error { (message) } } }.into_string()).into_response()
        }
        Err(error) if error.to_string().starts_with("no report is called") => (
            StatusCode::NOT_FOUND,
            Html(page::failed(&eagle.shell, &name, &error.to_string())),
        )
            .into_response(),
        Err(error) => failure(&eagle.shell, &name, &error),
    }
}

async fn rows(
    State(eagle): Shared,
    Path((name, dataset)): Path<(String, String)>,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    let drawn = with_report(&eagle, &name, query, move |_, loaded, data| match data.rows(&dataset) {
        Ok(rows) => Ok(page::rows(&loaded.report, &rows)),
        Err(error) => bail!("{error}"),
    })
    .await;
    fragment(drawn)
}

async fn detail(
    State(eagle): Shared,
    Path((name, dataset)): Path<(String, String)>,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    let row = query
        .iter()
        .rev()
        .find(|(key, _)| key == "_row")
        .map(|(_, row)| row.clone())
        .unwrap_or_default();
    let drawn = with_report(&eagle, &name, query, move |_, loaded, data| {
        let Ok(Json::Object(row)) = serde_json::from_str::<Json>(&row) else {
            bail!("a detail is of a row, given as JSON in _row");
        };
        let row: Map<String, Json> = row.into_iter().filter(|(column, _)| !column.starts_with('_')).collect();
        match data.detail(&dataset, &row) {
            Ok(rows) => Ok(page::rows(&loaded.report, &rows)),
            Err(error) => bail!("{error}"),
        }
    })
    .await;
    fragment(drawn)
}

async fn options(
    State(eagle): Shared,
    Path((name, param)): Path<(String, String)>,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    let q = query
        .iter()
        .rev()
        .find(|(key, _)| key == "q")
        .map(|(_, q)| q.clone())
        .unwrap_or_default();
    let found = with_report(&eagle, &name, query, move |worker, loaded, _| {
        control::choices(worker, &loaded.tables, &loaded.query, &param, &q)
    })
    .await;
    match found {
        Ok(found) => ([(header::CONTENT_TYPE, "application/json")], found.to_string()).into_response(),
        Err(error) => (StatusCode::BAD_REQUEST, hawk::script::message(&error)).into_response(),
    }
}

fn fragment(drawn: Result<String>) -> Response {
    match drawn {
        Ok(html) => Html(html).into_response(),
        Err(error) => {
            let message = hawk::script::message(&error);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Html(maud::html! { div.error { (message) } }.into_string()),
            )
                .into_response()
        }
    }
}

async fn download(
    State(eagle): Shared,
    Path((name, file)): Path<(String, String)>,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    let Some((dataset, extension)) = file.rsplit_once('.') else {
        return (StatusCode::NOT_FOUND, "no such file").into_response();
    };
    let (format, content_type) = match extension {
        "csv" => (hawk::format::Format::Csv, "text/csv"),
        "json" => (hawk::format::Format::Json, "application/json"),
        "parquet" => (hawk::format::Format::Parquet, "application/vnd.apache.parquet"),
        _ => return (StatusCode::NOT_FOUND, "no such file").into_response(),
    };
    let dataset = dataset.to_string();
    let body = with_report(&eagle, &name, query, move |_, _, data| {
        let stream = data.stream(&dataset)?;
        let body = Arc::new(std::sync::Mutex::new(Vec::new()));
        let look = hawk::format::Look {
            array: true,
            pretty: Some(false),
            header: Some(true),
            ..Default::default()
        };
        stream.write_to(hawk::io::Shared(body.clone()), format, look)?;
        let body = body.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        Ok(body.clone())
    })
    .await;
    match body {
        Ok(body) => {
            let disposition = format!("attachment; filename=\"{name}-{file}\"");
            (
                [
                    (header::CONTENT_TYPE, content_type.to_string()),
                    (header::CONTENT_DISPOSITION, disposition),
                ],
                body,
            )
                .into_response()
        }
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, hawk::script::message(&error)).into_response(),
    }
}

async fn asset(Path(file): Path<String>, Query(query): Query<Vec<(String, String)>>) -> Response {
    let Some(asset) = assets::find(&file) else {
        return (StatusCode::NOT_FOUND, "no such file").into_response();
    };
    let cache = match query.iter().any(|(key, _)| key == "v") {
        true => "public, max-age=31536000, immutable",
        false => "no-cache",
    };
    (
        [(header::CONTENT_TYPE, asset.kind), (header::CACHE_CONTROL, cache)],
        asset.body,
    )
        .into_response()
}

async fn widget(State(eagle): Shared, Path(file): Path<String>) -> Response {
    let found = file
        .strip_suffix(".js")
        .and_then(|name| eagle.widgets.iter().find(|(known, _)| known == name));
    match found {
        Some((_, body)) => ([(header::CONTENT_TYPE, "text/javascript")], body.clone()).into_response(),
        None => (StatusCode::NOT_FOUND, "no such widget").into_response(),
    }
}

fn failure(shell: &Shell, title: &str, error: &anyhow::Error) -> Response {
    let message = hawk::script::message(error);
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Html(page::failed(shell, title, &message)),
    )
        .into_response()
}

/// The errors that a page drawn by `page.rs` shows, from its `div class="error"`s.
fn errors(html: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (at, _) in html.match_indices("<div class=\"error\">") {
        let rest = &html[at + "<div class=\"error\">".len()..];
        if let Some(end) = rest.find("</div>") {
            found.push(
                rest[..end]
                    .replace("&quot;", "\"")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&"),
            );
        }
    }
    found
}

/// Checks each report of the current directory, writes what was found, and gives whether
/// every report passed.
fn check(run: bool, json: bool) -> Result<bool> {
    let worker = Worker::new()?;
    let cache = Cache::default();
    let dir = PathBuf::from(".");
    let mut found = Vec::new();
    for name in report::names(&dir)? {
        let mut problems = Vec::new();
        let path = report::file(&dir, &name)?;
        match report::load(&worker, &name, &path, &[]) {
            Err(error) => problems.push(hawk::script::message(&error)),
            Ok(loaded) => {
                for control in &loaded.params.controls {
                    if let (Some(error), false) = (&control.error, control.missing) {
                        problems.push(format!("param {:?}: {error}", control.name));
                    }
                }
                if run {
                    let data = Data::new(
                        &worker,
                        &loaded.datasets,
                        loaded.params.values.clone(),
                        &loaded.params.texts,
                        &cache,
                        loaded.key.clone(),
                    );
                    let details = loaded.report.details();
                    for dataset in &loaded.datasets {
                        if !details.contains(&dataset.name) {
                            if let Err(error) = data.rows(&dataset.name) {
                                if !problems.iter().any(|known| known.contains(&error)) {
                                    problems.push(error);
                                }
                            }
                        }
                    }
                    let mut queries = vec![Vec::new()];
                    for (tabs, titles) in loaded.report.tabs() {
                        queries.extend(
                            titles
                                .into_iter()
                                .skip(1)
                                .map(|title| vec![(format!("~{tabs}"), title)]),
                        );
                    }
                    for query in queries {
                        let shown = match report::load(&worker, &name, &path, &query) {
                            Ok(shown) => shown,
                            Err(error) => {
                                problems.push(hawk::script::message(&error));
                                continue;
                            }
                        };
                        let data = Data::new(
                            &worker,
                            &shown.datasets,
                            shown.params.values.clone(),
                            &shown.params.texts,
                            &cache,
                            shown.key.clone(),
                        );
                        let domain = |column: &str| domain(&worker, &shown, column);
                        let drawn = Drawn {
                            loaded: &shown,
                            data: &data,
                            domain: &domain,
                        };
                        for error in errors(&page::partial(&drawn)) {
                            if !problems.contains(&error) {
                                problems.push(error);
                            }
                        }
                    }
                }
            }
        }
        found.push((name, problems));
    }
    let passed = found.iter().all(|(_, problems)| problems.is_empty());
    if json {
        let list: Vec<Json> = found
            .iter()
            .map(|(name, problems)| json!({ "report": name, "ok": problems.is_empty(), "problems": problems }))
            .collect();
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else {
        for (name, problems) in &found {
            match problems.as_slice() {
                [] => println!("{name}: ok"),
                problems => {
                    for problem in problems {
                        println!("{name}: {problem}");
                    }
                }
            }
        }
    }
    Ok(passed)
}
