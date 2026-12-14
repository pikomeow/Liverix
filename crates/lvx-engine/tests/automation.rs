//! Automation: a macro runs its chain in order, `wait` parks it.

use std::time::{Duration, Instant};

use lvx_core::automation::{Action, Macro};
use lvx_core::project::Project;
use lvx_engine::Engine;
use lvx_engine::channel::{Command, EventKind};

#[tokio::test]
async fn macro_chain_waits_between_actions() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = Project::init(dir.path(), "main").unwrap();
    let ch = project.channel_mut("main").unwrap();
    ch.config.autostart = false;
    ch.automation.macros.push(Macro {
        id: "intro".into(),
        name: "Заставка".into(),
        actions: vec![
            Action::Log { text: "first".into() },
            Action::Wait { secs: 1.0 },
            Action::RunMacro { id: "tail".into() },
        ],
        ..Default::default()
    });
    ch.automation.macros.push(Macro { id: "tail".into(), actions: vec![Action::Log { text: "second".into() }], ..Default::default() });
    ch.save().unwrap();

    let engine = Engine::start(dir.path()).unwrap();
    let h = engine.channel("main").unwrap();
    let mut events = h.subscribe();
    h.send(Command::RunMacro { id: "intro".into() }).await.unwrap();
    assert!(h.send(Command::RunMacro { id: "missing".into() }).await.is_err());
    let t0 = Instant::now();
    let mut seen = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), async {
        while seen.len() < 2 {
            if let EventKind::Message { text } = events.recv().await.unwrap().kind {
                seen.push((text, t0.elapsed()));
            }
        }
    })
    .await
    .expect("both actions ran");
    assert_eq!(seen[0].0, "first");
    assert_eq!(seen[1].0, "second");
    assert!(seen[1].1 - seen[0].1 >= Duration::from_millis(900), "the wait is kept: {seen:?}");
    // saved and loaded back
    assert_eq!(Project::load(dir.path()).unwrap().channels[0].automation.macros.len(), 2);
}
