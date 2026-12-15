use indilegal_bench::schema::{FailureCode, TaskManifest};
use indilegal_bench::verifier_sandbox::run_isolated_verifier;
use std::path::{Path, PathBuf};

fn discover_task_dirs(tasks_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for suite_entry in std::fs::read_dir(tasks_dir).expect("read tasks dir") {
        let suite_path = suite_entry.unwrap().path();
        if !suite_path.is_dir() {
            continue;
        }
        for task_entry in std::fs::read_dir(&suite_path).expect("read suite dir") {
            let task_path = task_entry.unwrap().path();
            if task_path.is_dir() && task_path.join("task.toml").exists() {
                dirs.push(task_path);
            }
        }
    }
    dirs.sort();
    dirs
}

#[test]
fn all_18_seed_tasks_pass_gold_and_fail_bad_with_exact_code() {
    let task_dirs = discover_task_dirs(Path::new("tasks"));
    assert_eq!(
        task_dirs.len(),
        18,
        "Phase 2 requires 18 seed tasks (3 per suite T01-T06)"
    );

    for task_dir in &task_dirs {
        let manifest = TaskManifest::load_from_dir(task_dir)
            .unwrap_or_else(|e| panic!("failed to load {}: {e}", task_dir.display()));

        let gold_res = run_isolated_verifier(task_dir, &task_dir.join("gold_artifact.json"));
        assert!(
            gold_res.passed && gold_res.failure_code == FailureCode::Ok,
            "GOLD FAILED for {}: {:?}",
            manifest.id,
            gold_res
        );

        let expected_bad = manifest
            .fixtures
            .as_ref()
            .expect("fixtures.bad_failure_code required")
            .bad_failure_code;
        let bad_res = run_isolated_verifier(task_dir, &task_dir.join("bad_artifact.json"));
        assert!(
            !bad_res.passed && bad_res.failure_code == expected_bad,
            "BAD FIXTURE MISMATCH for {}: expected {:?}, got {:?}",
            manifest.id,
            expected_bad,
            bad_res
        );
    }
}
