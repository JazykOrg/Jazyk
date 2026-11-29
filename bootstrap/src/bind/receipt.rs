use super::*;
use crate::task_runtime::{self, BindingRun};
use base64::{engine::general_purpose::STANDARD, Engine};

const STALE: &str = "stale-test-evidence: ";
const INVALID: &str = "bad-test-receipt: ";

fn invalid(message: impl std::fmt::Display) -> String {
    format!("{INVALID}{message}")
}

pub(super) fn apply(
    gs: &GenSettings,
    row: &mut ReqRow,
    id: &str,
    headline_supplied: bool,
) -> Result<String, String> {
    let root = task_runtime::project_root(&gs.deliverable).map_err(invalid)?;
    let run = task_runtime::retained_binding_run(&root, id).map_err(invalid)?;
    let (_, tasks) = task_runtime::load(&root).map_err(invalid)?;
    if !tasks.iter().any(|task| task == &run.task) {
        return Err(format!(
            "{STALE}The saved task definition changed. Rerun the task."
        ));
    }

    // Even a task with a valid matching report cannot certify changed frozen inputs.
    let files_changed =
        run.result["files"]
            .as_object()
            .into_iter()
            .flatten()
            .any(|(path, bytes)| {
                run.inputs
                    .get(path)
                    .is_some_and(|seen| bytes.as_str() != Some(seen.as_str()))
            });
    if files_changed
        || run.result["deleted"]
            .as_array()
            .is_some_and(|paths| !paths.is_empty())
    {
        return Err(invalid("The task changed or removed frozen inputs."));
    }
    let cwd = root.join(&run.task.cwd);
    let execution_dir = gs.deliverable.join(&row.test.cwd);
    if cwd.components().ne(execution_dir.components()) {
        return Err(invalid(
            "The binding working directory does not match the saved task.",
        ));
    }

    let run_ref = format!("task:{}", run.task.id);
    let observe = |test: &TestRef, verdict: &str| -> Result<(String, String), String> {
        if test.kind != "programmatic"
            || test.run != run_ref
            || cwd
                .components()
                .ne(gs.deliverable.join(&test.cwd).components())
        {
            return Err(invalid(
                "Every binding case must select the same saved programmatic task.",
            ));
        }
        let (observed, detail) = task_runtime::case_verdict(&run.result, &test.name);
        if observed != verdict {
            return Err(invalid(format!(
                "Case `{}` has {detail}; expected {verdict}.",
                test.name
            )));
        }
        let hash = frozen_hash(&root, &gs.deliverable.join(&test.artifact), &run)?;
        Ok((hash, format!("run {id}: {}: {detail}", test.name)))
    };

    let execution_code = run.result["exit_code"]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok());
    for test in row.tests.values_mut() {
        let (hash, evidence) = observe(&test.test, &test.verdict)?;
        test.test_hash = hash;
        test.exit_code = execution_code;
        test.evidence = Some(crate::llm::truncate(&evidence, 400));
    }
    if headline_supplied || row.tests.is_empty() {
        let (hash, evidence) = observe(&row.test, &row.verdict)?;
        row.hashes.test = hash;
        row.evidence = Some(crate::llm::truncate(&evidence, 400));
    } else {
        row.hashes.test = row.tests.values().next().unwrap().test_hash.clone();
        row.evidence = Some(format!("run {id}: {} criterion case(s)", row.tests.len()));
    }
    row.exit_code = execution_code;

    let file_hashes = row
        .files
        .iter()
        .map(|file| {
            frozen_hash(&root, &gs.deliverable.join(file), &run)
                .map(|digest| (file.as_str(), digest))
        })
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    row.hashes.files = crate::gen::hash_files_with(&row.files, |file| file_hashes[file].clone());

    let live =
        task_runtime::capture_inputs(&root, &run.task).map_err(|why| format!("{STALE}{why}"))?;
    if task_runtime::input_hash(&live) != run.fingerprint {
        return Err(format!(
            "{STALE}Workspace bytes changed since the run. Rerun the task."
        ));
    }
    Ok(run.fingerprint)
}

fn frozen_hash(root: &Path, path: &Path, run: &BindingRun) -> Result<String, String> {
    if crate::vfs::is_symlink(path) {
        return Err(invalid(
            "Receipt-backed artifacts and implementation files must be regular files.",
        ));
    }
    let relative = path
        .strip_prefix(root)
        .ok()
        .and_then(Path::to_str)
        .ok_or_else(|| invalid("The binding path is outside the task workspace."))?;
    let encoded = run
        .inputs
        .get(relative)
        .ok_or_else(|| invalid(format!("The task did not capture `{relative}`.")))?;
    let bytes = STANDARD.decode(encoded).map_err(invalid)?;
    Ok(hash_hex(&String::from_utf8_lossy(&bytes)))
}
