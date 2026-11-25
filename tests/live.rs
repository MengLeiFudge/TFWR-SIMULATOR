//! Asset-dependent integration tests. Set TFWR_LIVE_ASSETS to a local asset bundle.
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::PathBuf, time::Duration};
use tfwr_engine::{
    live::{LiveConfig, LiveGame, Scenario, Status},
    run,
};

fn assets() -> PathBuf {
    std::env::var_os("TFWR_LIVE_ASSETS")
        .map(PathBuf::from)
        .expect("TFWR_LIVE_ASSETS must point to data.json and binding.json")
}

#[cfg(feature = "ordinary-farm")]
mod child_simulation {
    use super::*;

    fn ordinary(parent: &str, child: &str) -> LiveGame {
        let mut unlocks: Vec<_> = tfwr_engine::board::RESET_UNLOCKS
            .iter()
            .map(|n| n.to_string())
            .collect();
        unlocks.extend(["expand", "expand_3", "speed", "speed_4"].map(String::from));
        let mut farm = game(Scenario::Ordinary {
            unlocks,
            items: Default::default(),
            seed: 726611,
        });
        farm.set_sources(BTreeMap::from([
            ("parent".into(), parent.into()),
            ("child".into(), child.into()),
        ]));
        farm.start("parent").unwrap();
        farm
    }

    #[test]
    #[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
    fn private_children_return_time_and_copy_globals() {
        let mut farm = ordinary(
            "for i in range(2):\n    result = simulate('child', [], {}, {'shared': [i]}, 7, 128)\n    quick_print(result)\nmove(North)\nquick_print(get_pos_y())",
            "quick_print(shared)\nshared.append(99)\nmove(North)\nquick_print(get_pos_y())",
        );
        finish(&mut farm, f64::INFINITY);
        assert_eq!(
            farm.drain_output(),
            ["[0]", "0", "0.51", "[1]", "0", "0.51", "1"]
        );
        assert_eq!(farm.view().time_ns, 302716564);
    }

    #[test]
    #[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
    fn private_child_globals_preserve_directions_as_dictionary_keys() {
        let mut farm = ordinary(
            "simulate('child', [], {}, {'directions': {West: North}}, 7, 128)\n",
            "quick_print(directions[West] == North)\n",
        );
        finish(&mut farm, f64::INFINITY);
        assert_eq!(farm.drain_output(), ["True"]);
    }

    #[test]
    #[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
    fn child_error_and_stop_preserve_parent_farm() {
        let parent = "move(East)\nresult=simulate('child', [], {}, {}, 7, 128)\nmove(North)\n";
        for (child, fault) in [
            ("till()\na=[]\na[0]\n", true),
            ("till()\nwhile True:\n    do_a_flip()\n", false),
        ] {
            let mut farm = ordinary(parent, child);
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                farm.advance(
                    Duration::from_millis(1),
                    f64::INFINITY,
                    Duration::from_millis(2),
                );
                if if fault {
                    farm.status() == Status::Error
                } else {
                    farm.view().cells[0].ground == "soil"
                } {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "{:?}",
                    farm.view().error
                );
            }
            if fault {
                assert_eq!(farm.view().error.unwrap().module.as_deref(), Some("child"));
            }
            farm.stop();
            assert_eq!(farm.status(), Status::Idle);
            let root = farm.view();
            assert_eq!((root.drones[0].x, root.drones[0].y), (1, 0));
            assert_eq!(root.cells[0].ground, "grassland");
        }
    }
}
fn game(scenario: Scenario) -> LiveGame {
    let root = assets();
    LiveGame::new(LiveConfig {
        assets: root.join("data.json"),
        binding: root.join("binding.json"),
        scenario,
    })
    .unwrap()
}
fn sandbox() -> LiveGame {
    game(Scenario::Sandbox {
        unlocks: vec![
            ("expand".into(), 9),
            ("speed".into(), 5),
            ("megafarm".into(), 3),
        ],
        items: vec![("hay".into(), 100.0)],
        world_size: Some(4),
    })
}
fn finish(game: &mut LiveGame, scale: f64) {
    for _ in 0..100_000 {
        if game.advance(Duration::from_millis(1), scale, Duration::from_secs(1)) != Status::Running
        {
            assert_eq!(game.status(), Status::Finished, "{:?}", game.view().error);
            return;
        }
    }
    panic!("test script did not finish");
}
struct Temp(PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("tfwr-live-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
#[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
fn sandbox_workspace_drones_output_and_restart() {
    let mut game = sandbox();
    let initial = game.view();
    assert_eq!(
        (initial.width, initial.height, initial.cells.len()),
        (4, 4, 16)
    );
    game.set_sources(BTreeMap::from([
        ("worker".into(), "def work():\n\tfor i in range(10):\n\t\tmove(North)\n".into()),
        ("main".into(), "import worker\ndrone = spawn_drone(worker.work)\nfor i in range(10):\n\tmove(East)\nquick_print('done')\nwait_for(drone)\n".into())]));
    game.start("main").unwrap();
    // Edits are staged for the next run; imports in this run keep their bytes.
    game.set_sources(BTreeMap::from([(
        "main".into(),
        "quick_print('restart')".into(),
    )]));
    let mut saw_child = false;
    for _ in 0..10_000 {
        let status = game.advance(Duration::from_millis(5), 1.0, Duration::from_secs(1));
        saw_child |= game.view().drones.len() > 1;
        if status != Status::Running {
            break;
        }
    }
    assert_eq!(game.status(), Status::Finished, "{:?}", game.view().error);
    assert!(saw_child);
    assert!(game.view().time_ns > initial.time_ns);
    assert_ne!(game.view().drones[0].x, initial.drones[0].x);
    assert_eq!(game.drain_output(), vec!["done"]);
    assert!(game.drain_output().is_empty());
    game.start("main").unwrap();
    finish(&mut game, f64::INFINITY);
    assert_eq!(game.drain_output(), vec!["restart"]);
}

#[test]
#[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
fn leaderboard_speed_and_batch_completion_are_identical() {
    // No random decisions: independently created vanilla leaderboard streams
    // remain OS-backed. Completion compares the same deterministic actions.
    let source = "for i in range(20):\n\tmove(North)\n\tx = i * i\nquick_print(x)\n";
    let scenario = || Scenario::Leaderboard {
        name: "fastest_reset".into(),
        seed: Some(1),
    };
    let mut slow = game(scenario());
    let mut fast = game(scenario());
    for game in [&mut slow, &mut fast] {
        game.set_sources(BTreeMap::from([("main".into(), source.into())]));
        game.start("main").unwrap();
    }
    finish(&mut slow, 1.0);
    finish(&mut fast, f64::INFINITY);
    assert_eq!(slow.view().time_ns, fast.view().time_ns);
    assert_eq!(slow.view().items, fast.view().items);
    assert_eq!(slow.drain_output(), fast.drain_output());
    let hash: String = Sha256::digest(source.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let temp = Temp::new("batch");
    let request = temp.0.join("request.json");
    std::fs::write(&request, serde_json::to_vec(&json!({
        "schema":"tfwr-rust-run-v1","mode":"normal","rng_policies":false,
        "entry":"main","sources":{"main":source},"seed":1,"leaderboard":"fastest_reset",
        "compiler_manifest":{"mode":"normal","entry":"main","rng_references":[],"modules":{"main":{"output_sha256":hash}}}
    })).unwrap()).unwrap();
    let root = assets();
    let batch = run::execute(
        &root.join("data.json"),
        &root.join("binding.json"),
        &request,
    )
    .unwrap();
    assert_eq!(batch["status"], "finished");
    assert_eq!(batch["simulated_ns"].as_u64(), Some(fast.view().time_ns));
    assert_eq!(batch["goal_met"], fast.view().goal_met);
    // Finishing the program never pretends it reached the reset goal.
    assert!(!fast.view().goal_met);
}

#[test]
#[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
fn located_parse_and_import_runtime_errors() {
    let mut game = sandbox();
    game.set_sources(BTreeMap::from([("broken".into(), "if :\n".into())]));
    assert!(game.start("broken").is_err());
    let error = game.view().error.unwrap();
    assert_eq!(error.module.as_deref(), Some("broken"));
    assert_eq!(error.position.unwrap().line, 1);
    game.set_sources(BTreeMap::from([
        ("main".into(), "import broken\n".into()),
        ("broken".into(), "x = 1 / 0\n".into()),
    ]));
    game.start("main").unwrap();
    assert_eq!(
        game.advance(Duration::ZERO, f64::INFINITY, Duration::from_secs(1)),
        Status::Error
    );
    let error = game.view().error.unwrap();
    assert_eq!(error.module.as_deref(), Some("broken"));
    assert_eq!(error.position.unwrap().line, 1);
    game.stop();
    assert!(!game.view().executing);
}

#[test]
#[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
fn stopped_sandbox_save_restores_farm_clock_workspace_and_future() {
    let temp = Temp::new("save");
    let save = temp.0.join("rust.json");
    let mut original = sandbox();
    original.set_sources(BTreeMap::from([(
        "main".into(),
        "while True:\n\tmove(North)\n\tharvest()\n".into(),
    )]));
    original.start("main").unwrap();
    assert!(original.save(&save).is_err());
    original.advance(Duration::from_secs(2), 1.0, Duration::from_secs(1));
    original.stop();
    original.advance(Duration::from_secs(1), 1.0, Duration::from_secs(1));
    original.save(&save).unwrap();
    let mut restored = game(Scenario::Load { path: save });
    assert_eq!(original.view(), restored.view());
    assert_eq!(original.sources(), restored.sources());
    for game in [&mut original, &mut restored] {
        game.set_sources(BTreeMap::from([(
            "main".into(),
            "harvest()\nmove(East)\n".into(),
        )]));
        game.start("main").unwrap();
        finish(game, f64::INFINITY);
    }
    assert_eq!(original.view(), restored.view());
}

#[test]
#[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
fn import_v3_is_read_only_and_starts_fresh() {
    let temp = Temp::new("import");
    let native = temp.0.join("save.json");
    let bytes = serde_json::to_vec(&json!({"version":3,"items":{"serializeList":[{"name":"hay","nr":123.0}]},"unlocks":["expand_9","speed_5","debug","debug_2"]})).unwrap();
    std::fs::write(&native, &bytes).unwrap();
    std::fs::write(temp.0.join("main.py"), "quick_print(123)\n").unwrap();
    let mut game = game(Scenario::ImportSave {
        directory: temp.0.clone(),
    });
    assert!(!game.warnings().is_empty());
    assert_eq!((game.view().width, game.view().height), (32, 32));
    assert_eq!(
        game.view()
            .items
            .iter()
            .find(|(name, _)| name == "hay")
            .unwrap()
            .1,
        123.0
    );
    game.start("main").unwrap();
    finish(&mut game, f64::INFINITY);
    assert_eq!(game.drain_output(), vec!["123"]);
    assert_eq!(std::fs::read(native).unwrap(), bytes);
    assert_eq!(std::fs::read_dir(&temp.0).unwrap().count(), 2);
}

#[test]
#[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
fn invalid_scales_and_zero_budgets_do_no_work() {
    let mut game = sandbox();
    let initial = game.view();
    for scale in [0.0, -1.0, f64::NAN, f64::NEG_INFINITY] {
        game.advance(Duration::from_secs(1), scale, Duration::from_secs(1));
        assert_eq!(game.view(), initial);
    }
    game.advance(Duration::from_secs(1), f64::INFINITY, Duration::ZERO);
    assert_eq!(game.view(), initial);
}

#[test]
#[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
fn farm_growth_and_join_results_are_independent_of_frame_scale() {
    let temp = Temp::new("speeds");
    let path = temp.0.join("initial.json");
    let mut initial = game(Scenario::Sandbox {
        unlocks: vec![
            ("expand".into(), 9),
            ("megafarm".into(), 3),
            ("plant".into(), 1),
            ("sunflowers".into(), 1),
            ("carrots".into(), 1),
            ("watering".into(), 1),
        ],
        items: vec![
            ("hay".into(), 10000.0),
            ("wood".into(), 10000.0),
            ("carrot".into(), 10000.0),
            ("water".into(), 100.0),
        ],
        world_size: Some(4),
    });
    initial.set_sources(BTreeMap::from([("main".into(),
        "def worker():\n\tfor i in range(4):\n\t\tharvest()\n\t\ttill()\n\t\tplant(Entities.Sunflower)\n\t\tuse_item(Items.Water)\n\t\tmove(North)\n\treturn 42\ndrone = spawn_drone(worker)\nfor i in range(30):\n\tmove(East)\nquick_print(wait_for(drone))\nharvest()\n".into())]));
    initial.save(&path).unwrap();
    let mut expected = game(Scenario::Load { path: path.clone() });
    expected.start("main").unwrap();
    finish(&mut expected, f64::INFINITY);
    let expected_output = expected.drain_output();
    for scale in [0.25, 1.0, 8.0, 100.0] {
        let mut actual = game(Scenario::Load { path: path.clone() });
        actual.start("main").unwrap();
        finish(&mut actual, scale);
        assert_eq!(actual.view(), expected.view(), "scale={scale}");
        assert_eq!(actual.drain_output(), expected_output);
    }
}

#[test]
#[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
fn rust_save_rejects_native_destinations_and_mismatched_binding() {
    let temp = Temp::new("rejections");
    let native = temp
        .0
        .join("AppData/LocalLow/TheFarmerWasReplaced/TheFarmerWasReplaced/Saves/Save2");
    std::fs::create_dir_all(&native).unwrap();
    let game = sandbox();
    assert!(game.save(&native.join("rust.json")).is_err());
    assert!(!native.join("rust.json").exists());
    let path = temp.0.join("rust.json");
    game.save(&path).unwrap();
    let mut save: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    save["asset_sha256"] = json!("wrong");
    std::fs::write(&path, serde_json::to_vec(&save).unwrap()).unwrap();
    let root = assets();
    assert!(
        LiveGame::new(LiveConfig {
            assets: root.join("data.json"),
            binding: root.join("binding.json"),
            scenario: Scenario::Load { path }
        })
        .is_err()
    );
}

#[test]
#[ignore = "requires local game assets via TFWR_LIVE_ASSETS"]
fn render_snapshots_are_read_only_on_a_full_size_farm() {
    let game = game(Scenario::Sandbox {
        unlocks: vec![("expand".into(), 9)],
        items: vec![],
        world_size: Some(32),
    });
    let before = game.view();
    assert_eq!(before.cells.len(), 1024);
    let began = std::time::Instant::now();
    for _ in 0..1000 {
        std::hint::black_box(game.view());
    }
    println!(
        "32x32 snapshot average: {:.1} microseconds",
        began.elapsed().as_secs_f64() * 1000.0
    );
    assert_eq!(game.view(), before);
}
