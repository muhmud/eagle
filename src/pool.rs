//! Threads that each hold a hawk engine and run the jobs that requests send them.
//!
//!   worker   one thread's engine, with eagle's names run into it from `prelude.lua`
//!            and its built-in controls from `controls.lua`
//!   job      a function of a worker that a request sends, whose answer it awaits
//!
//! NOTE: an engine cannot leave its thread, so a job gives back only what is `Send`,
//! such as rows as JSON, and never a stream or a Lua value.

use std::sync::{mpsc, Arc, Mutex};

use anyhow::{anyhow, Context, Result};
use hawk::script::embed::Engine;
use hawk::script::Program;
use mlua::Function;

/// The engine of a thread, and the helpers that `prelude.lua` returns.
pub struct Worker {
    pub engine: Engine,
    /// `proxy(values, read)`: the params as a dataset sees them.
    pub proxy: Function,
    /// `leaves(stream, by, measures)`: a stream grouped for a pivot.
    pub leaves: Function,
    /// The blocks that a control draws itself with.
    pub ui: mlua::Table,
    /// `choices(c, p, q)`: the options of a param, as pairs.
    pub choices: Function,
    /// `resolve(views, p)`: views with their functions of the params called.
    pub resolve: Function,
}

type Job = Box<dyn FnOnce(&Worker) + Send>;

#[derive(Clone)]
pub struct Pool {
    jobs: mpsc::Sender<Job>,
}

impl Pool {
    /// A pool of `threads` workers, made before it returns so that one that fails to
    /// start fails the pool.
    pub fn new(threads: usize) -> Result<Pool> {
        let (jobs, taken) = mpsc::channel::<Job>();
        let taken = Arc::new(Mutex::new(taken));
        for number in 0..threads {
            let taken = taken.clone();
            let (started, start) = mpsc::channel();
            std::thread::Builder::new()
                .name(format!("eagle-{number}"))
                .spawn(move || {
                    let worker = match Worker::new() {
                        Ok(worker) => {
                            let _ = started.send(Ok(()));
                            worker
                        }
                        Err(error) => {
                            let _ = started.send(Err(error));
                            return;
                        }
                    };
                    loop {
                        let job = taken.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).recv();
                        let Ok(job) = job else {
                            return;
                        };
                        job(&worker);
                    }
                })?;
            start.recv().context("a worker ended as it started")??;
        }
        Ok(Pool { jobs })
    }

    /// What `job` gives, run by the first worker that is free.
    pub async fn run<T: Send + 'static>(&self, job: impl FnOnce(&Worker) -> T + Send + 'static) -> Result<T> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        self.jobs
            .send(Box::new(move |worker| {
                let _ = answer.send(job(worker));
            }))
            .map_err(|_| anyhow!("the workers have stopped"))?;
        answered.await.context("a worker failed during a job")
    }
}

impl Worker {
    pub fn new() -> Result<Worker> {
        let engine = Engine::new()?;
        let returned = engine.run(&Program {
            name: "=prelude".to_string(),
            text: include_str!("prelude.lua").to_string(),
        })?;
        let Some(mlua::Value::Table(names)) = returned.into_iter().next() else {
            return Err(anyhow!("prelude.lua returns a table of eagle's own names"));
        };
        engine.run(&Program {
            name: "=controls".to_string(),
            text: include_str!("controls.lua").to_string(),
        })?;
        Ok(Worker {
            engine,
            proxy: names.get("proxy")?,
            leaves: names.get("leaves")?,
            ui: names.get("ui")?,
            choices: names.get("choices")?,
            resolve: names.get("resolve")?,
        })
    }
}
