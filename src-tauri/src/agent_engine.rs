//! Tauri commands that expose the agent engine's decisions (`tcon_core::agent`) to the desktop
//! UI. The desktop still launches agents in its own terminals (`src/tasks/agent.ts`), but what
//! may start, in which order and why a task waits is decided here, by the same code the headless
//! host runs.
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};
use tcon_core::agent::{
    pump::{QueuePreview, queue_preview, sched_input, streams_elsewhere},
    schedule::{
        PlanMeta, StreamInput, StreamSched, insert_into_queue, plan_meta, schedule,
        schedule_streams,
    },
    window::{self, Closer, Step},
};
use tcon_core::machine;
use tcon_core::tasks;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleOut {
    /// Ids to start now, in order.
    start: Vec<String>,
    /// New `batch` of the board (batch mode), when it changes.
    batch: Option<Vec<String>>,
    /// Why queued tasks are not starting.
    waiting: std::collections::BTreeMap<String, String>,
    /// The queue in start order.
    queue: Vec<String>,
}

/// Who this desktop is, and whether it runs a board's automation.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineOut {
    id: String,
    name: String,
    /// The board is synced with a host.
    synced: bool,
    /// Auto-pickup, inbox planning, review and ship of this board run here.
    automation: bool,
}

#[tauri::command]
pub async fn agent_machine(root: String) -> Result<MachineOut, String> {
    blocking(move || {
        let m = machine::local();
        let state = tcon_core::sync::engine::load_state(std::path::Path::new(&root));
        MachineOut {
            automation: machine::automation_here(&root, &tasks::load(&root).board.settings, &m.id),
            synced: !state.host_root.is_empty(),
            id: m.id,
            name: m.name,
        }
    })
    .await
}

/// Move a card another machine holds to this one (`tcon_core::machine::take_over`).
#[tauri::command]
pub async fn agent_take_over(root: String, id: String) -> Result<(), String> {
    blocking(move || machine::take_over(&root, &id, &machine::me())).await?
}

/// What may start now on this board. `running` = ids whose agent has a live terminal in the app.
#[tauri::command]
pub async fn agent_schedule(
    root: String,
    running: Vec<String>,
    one_shot: bool,
) -> Result<ScheduleOut, String> {
    blocking(move || {
        let state = tasks::load(&root);
        let live: HashSet<String> = running.into_iter().collect();
        let input = sched_input(&state, &live, one_shot, &machine::me());
        let r = schedule(&input);
        ScheduleOut {
            start: r.start,
            batch: r.batch,
            waiting: r.waiting,
            queue: input.queue,
        }
    })
    .await
}

/// What to do now about scheduled agents whose time window closed (`agent::window`).
/// `live` = ids whose agent has a live terminal in the app; `tmux:` panes are the host's.
#[tauri::command]
pub async fn agent_window_steps(root: String, live: Vec<String>) -> Result<Vec<Step>, String> {
    static CLOSER: LazyLock<Mutex<Closer>> = LazyLock::new(Default::default);
    blocking(move || {
        let state = tasks::load(&root);
        let me = machine::me();
        let mine: Vec<_> = state
            .tasks
            .into_iter()
            .filter(|t| !t.pane_id.starts_with("tmux:") && machine::runs_here(t.runner(), &me))
            .collect();
        let s = &state.board.settings;
        CLOSER.lock().unwrap_or_else(|e| e.into_inner()).steps(
            &root,
            &mine,
            window::open_at(s, window::now()),
            &live.into_iter().collect(),
            i64::from(s.schedule_grace_min) * 60_000,
            chrono::Utc::now().timestamp_millis(),
        )
    })
    .await
}

/// Queue a scheduled card the window cut off, to continue next time.
#[tauri::command]
pub async fn agent_window_park(root: String, id: String) -> Result<(), String> {
    blocking(move || window::park(&root, &id)).await?
}

/// Whether scheduled cards may run on this board now, and what the waiting ones are told.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowOut {
    open: bool,
    waits: Option<String>,
    save_message: String,
}

#[tauri::command]
pub async fn agent_window(root: String) -> Result<WindowOut, String> {
    blocking(move || {
        let s = tasks::load(&root).board.settings;
        let now = window::now();
        WindowOut {
            open: window::open_at(&s, now),
            waits: window::waits(&s, now),
            save_message: window::save_message(s.schedule_grace_min),
        }
    })
    .await
}

/// The Run queue panel: start order, why tasks wait, start groups, plan phases.
#[tauri::command]
pub async fn agent_queue_preview(
    root: String,
    running: Vec<String>,
) -> Result<QueuePreview, String> {
    blocking(move || {
        let live: HashSet<String> = running.into_iter().collect();
        queue_preview(&tasks::load(&root), &live, &machine::me())
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamIn {
    key: String,
    phase: u32,
    tasks: Vec<String>,
    files: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamsOut {
    start: Vec<String>,
    waiting: std::collections::BTreeMap<String, String>,
}

/// Which plan streams may start now.
#[tauri::command]
pub async fn agent_schedule_streams(
    root: String,
    streams: Vec<StreamIn>,
    running: Vec<String>,
    max_agents: usize,
    paused: bool,
    one_shot: bool,
) -> Result<StreamsOut, String> {
    blocking(move || {
        let state = tasks::load(&root);
        let streams: Vec<_> = streams
            .into_iter()
            .map(|s| StreamSched {
                key: s.key,
                phase: s.phase,
                tasks: s.tasks,
                files: s.files,
            })
            .collect();
        let r = schedule_streams(&StreamInput {
            elsewhere: streams_elsewhere(&state, &streams, &machine::me()),
            streams,
            tasks: state
                .tasks
                .iter()
                .map(|t| (t.id.clone(), (t.status.clone(), t.agent.clone())))
                .collect(),
            running,
            max_agents,
            paused,
            one_shot,
        });
        StreamsOut {
            start: r.start,
            waiting: r.waiting,
        }
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaIn {
    id: String,
    #[serde(default)]
    depends: Vec<String>,
    #[serde(default)]
    sections: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaOut {
    files: Option<Vec<String>>,
    parallel_safe: Option<bool>,
    depends: Vec<String>,
    phase: Option<u32>,
    conflicts_with: Vec<String>,
}

fn meta_out(m: PlanMeta) -> MetaOut {
    MetaOut {
        files: m.files,
        parallel_safe: m.parallel_safe,
        depends: m.depends,
        phase: m.phase,
        conflicts_with: m.conflicts_with,
    }
}

/// The triage lines (`Files:`, `Depends:`, ...) of tasks' plans, in the order given.
#[tauri::command]
pub async fn agent_plan_meta(tasks: Vec<MetaIn>) -> Result<Vec<MetaOut>, String> {
    blocking(move || {
        tasks
            .iter()
            .map(|t| meta_out(plan_meta(&t.id, &t.depends, &t.sections)))
            .collect()
    })
    .await
}

/// Put ids into a queue at the end, the front or by priority.
#[tauri::command]
pub async fn agent_insert_queue(
    queue: Vec<String>,
    ids: Vec<String>,
    position: String,
    priorities: HashMap<String, String>,
) -> Result<Vec<String>, String> {
    blocking(move || {
        insert_into_queue(&queue, &ids, &position, |id| {
            priorities.get(id).cloned().unwrap_or_else(|| "none".into())
        })
    })
    .await
}
