//! eagle serves the reports in a directory, each a Lua file that hawk runs; see
//! `report.rs` for what a file holds.
//!
//!   GET /                       the list of reports
//!   GET /r/{name}?param=...     a report's page, or its results alone for htmx
//!   GET /r/{name}/{data}.{ext}  every row of a report's dataset, as CSV, JSON or Parquet
//!   GET /assets/{file}          eagle.css and eagle.js, which every page loads

mod format;
mod page;
mod pool;
mod report;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use clap::Parser;

use crate::pool::Pool;

#[derive(Parser)]
#[command(version, about = "Serve reports on your data, written in Lua and run by hawk")]
struct Cli {
    /// The directory of report files, each NAME.lua. eagle runs in it, so a report
    /// reads files by paths relative to it.
    dir: PathBuf,
    /// Where to listen.
    #[arg(long, default_value = "127.0.0.1:8080")]
    listen: String,
    /// How many reports run at once, each on a thread with its own Lua.
    #[arg(long, default_value_t = 4)]
    threads: usize,
}

struct Eagle {
    dir: PathBuf,
    pool: Pool,
}

type Shared = State<Arc<Eagle>>;

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    std::env::set_current_dir(&cli.dir).with_context(|| format!("cannot serve {}", cli.dir.display()))?;
    let eagle = Arc::new(Eagle {
        dir: PathBuf::from("."),
        pool: Pool::new(cli.threads.max(1))?,
    });
    let app = Router::new()
        .route("/", get(index))
        .route("/r/{name}", get(show))
        .route("/r/{name}/{file}", get(download))
        .route("/assets/{file}", get(asset))
        .with_state(eagle);
    let listener = tokio::net::TcpListener::bind(&cli.listen).await?;
    eprintln!("eagle: serving http://{}", listener.local_addr()?);
    axum::serve(listener, app).await?;
    Ok(())
}

async fn index(State(eagle): Shared) -> Response {
    let dir = eagle.dir.clone();
    let listed = eagle
        .pool
        .run(move |worker| -> Result<Vec<(String, Result<String, String>)>> {
            let mut reports = Vec::new();
            for name in report::names(&dir)? {
                let title = report::file(&dir, &name)
                    .and_then(|path| report::describe(worker, &name, &path))
                    .map(|report| report.title)
                    .map_err(|error| hawk::script::message(&error));
                reports.push((name, title));
            }
            Ok(reports)
        })
        .await;
    match listed.and_then(|listed| listed) {
        Ok(reports) => Html(page::index(&reports)).into_response(),
        Err(error) => failure("Reports", &error),
    }
}

async fn show(
    State(eagle): Shared,
    Path(name): Path<String>,
    Query(query): Query<Vec<(String, String)>>,
    RawQuery(raw): RawQuery,
    headers: HeaderMap,
) -> Response {
    let path = match report::file(&eagle.dir, &name) {
        Ok(path) => path,
        Err(error) => return (StatusCode::NOT_FOUND, Html(page::failed(&name, &error.to_string()))).into_response(),
    };
    let shown = name.clone();
    let ran = eagle
        .pool
        .run(move |worker| report::run(worker, &shown, &path, &query))
        .await;
    let raw = raw.unwrap_or_default();
    match ran.and_then(|ran| ran) {
        Ok(ran) if headers.contains_key("hx-request") => Html(page::results(&ran, &raw)).into_response(),
        Ok(ran) => Html(page::report(&ran, &raw)).into_response(),
        Err(error) => failure(&name, &error),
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
    let path = match report::file(&eagle.dir, &name) {
        Ok(path) => path,
        Err(error) => return (StatusCode::NOT_FOUND, error.to_string()).into_response(),
    };
    let shown = name.clone();
    let wanted = dataset.to_string();
    let body = eagle
        .pool
        .run(move |worker| report::export(worker, &shown, &path, &query, &wanted, format))
        .await;
    match body.and_then(|body| body) {
        Ok(body) => {
            let disposition = format!("attachment; filename=\"{name}-{file}\"");
            let headers = [
                (header::CONTENT_TYPE, content_type.to_string()),
                (header::CONTENT_DISPOSITION, disposition),
            ];
            (headers, body).into_response()
        }
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, hawk::script::message(&error)).into_response(),
    }
}

async fn asset(Path(file): Path<String>) -> Response {
    let (body, content_type) = match file.as_str() {
        "eagle.css" => (include_str!("eagle.css"), "text/css"),
        "eagle.js" => (include_str!("eagle.js"), "text/javascript"),
        _ => return (StatusCode::NOT_FOUND, "no such file").into_response(),
    };
    ([(header::CONTENT_TYPE, content_type)], body).into_response()
}

fn failure(title: &str, error: &anyhow::Error) -> Response {
    let message = hawk::script::message(error);
    (StatusCode::INTERNAL_SERVER_ERROR, Html(page::failed(title, &message))).into_response()
}
