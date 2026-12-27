// The criteria a generation or a binding needs, written by its own sessions first.
use super::super::e2e::{build, capture, f1_copy, ScriptedRunner};
use super::*;
use crate::control::begin_internal_build;
use std::path::PathBuf;

// The f1 example compiled, with a deliverable to generate. Compiling derived no criteria:
// generation is manual and nobody asked for it.
fn compiled(tag: &str) -> (PathBuf, Project, ScriptedRunner) {
    let (dir, _) = f1_copy(tag);
    let settings = dir.join(".jazyk/jazyk.toml");
    let text = crate::vfs::read_to_string(&settings).unwrap();
    crate::vfs::write(&settings, format!("{text}source = [\"product/**\"]\n")).unwrap();
    let project = Project::load(&dir);
    let runner = ScriptedRunner::new(&project);
    let (report, _) = build(&project, &runner);
    assert!(report.converged(), "{}", report.verdict);
    assert!(Store::load(&project.out).graph.criteria.is_empty());
    (dir, project, runner)
}

fn before_generating(
    project: &Project,
    runner: &ScriptedRunner,
    entities: &[String],
) -> CriteriaRun {
    let (trace, _) = capture();
    let build = begin_internal_build(project, &project.out, "generate").expect("the lease");
    crate::runner::SessionRunner::set_build_token(runner, Some(build.token().to_string()));
    before_generation(
        project,
        &project.out,
        runner,
        &build,
        entities,
        false,
        &trace,
    )
    .unwrap()
}

// The entities leading a requirement that carries a criterion.
fn with_criteria(store: &Store) -> BTreeSet<String> {
    let owners = store.graph.criteria.values().map(|c| &c.requirement);
    owners
        .map(|r| store.graph.requirements[r].entities[0].clone())
        .collect()
}

// Mirrors docs/consumers/gen.md#command.
#[test]
fn a_generation_writes_the_criteria_of_its_own_targets_first() {
    let (dir, project, runner) = compiled("criteria-first");
    let owed = goals::criteria_owed(&Store::load(&project.out), &GenSettings::resolve(&project));
    assert!(owed.len() > 1, "{owed:?}");
    let one = owed.keys().next().unwrap().clone();
    let run = before_generating(&project, &runner, std::slice::from_ref(&one));
    assert_eq!((run.sessions, run.left.len()), (1, 0), "{run:?}");
    let store = Store::load(&project.out);
    assert_eq!(with_criteria(&store), BTreeSet::from([one.clone()]));
    // Every other entity still owes them, and the project's mode is as it was.
    assert_eq!(
        goals::criteria_owed(&store, &GenSettings::resolve(&project)).len(),
        owed.len() - 1
    );
    assert_eq!(Control::load(&project, &project.out).generate, "manual");
    // Nothing is owed for the same target again.
    let again = before_generating(&project, &runner, &[one]);
    assert_eq!(again, CriteriaRun::default());
    // An unnamed run covers every entity it will generate, over as many batches as needed.
    let rest = before_generating(&project, &runner, &[]);
    assert!(rest.left.is_empty(), "{rest:?}");
    assert!(
        goals::criteria_owed(&Store::load(&project.out), &GenSettings::resolve(&project))
            .is_empty()
    );
    assert!(crate::control::leases(&project.out).is_empty());
    crate::vfs::remove_dir_all(&dir).ok();
}

// A session that never finishes costs its criteria, not the command.
#[test]
fn criteria_a_session_cannot_finish_are_reported_and_the_command_goes_on() {
    let (dir, project, runner) = compiled("criteria-left");
    let one = goals::criteria_owed(&Store::load(&project.out), &GenSettings::resolve(&project))
        .into_keys()
        .next()
        .unwrap();
    runner.fail_batches_of("derive-criteria", crate::limits::GOAL_ATTEMPTS);
    let run = before_generating(&project, &runner, std::slice::from_ref(&one));
    let goal = goals::goal_id("derive-criteria", &one);
    assert_eq!(run.left.len(), 1, "{run:?}");
    assert_eq!(run.left[0].0, goal);
    assert!(run.left[0].1.contains("left open after"), "{run:?}");
    let lines = run.lines();
    assert!(
        lines[0].starts_with(&format!("criteria: {goal} stays open: left open after")),
        "{lines:?}"
    );
    crate::vfs::remove_dir_all(&dir).ok();
}

// An approval covers the work that was asked for: a batch of criteria keeps it for the
// next one, a document that changed in between does not.
// Mirrors docs/compiler/control-plane.md#modes-and-releases.
#[test]
fn a_release_outlives_the_criteria_it_paid_for_and_ends_with_a_document_edit() {
    let (dir, project, runner) = compiled("criteria-release");
    crate::control::release(&project, &project.out, Some("generate"));
    let released = |out: &Path| {
        let generation = crate::store::read_generation(out);
        Control::load(&project, out).allows_generation(generation)
    };
    assert!(released(&project.out));
    let before = crate::store::read_generation(&project.out);
    let one = goals::criteria_owed(&Store::load(&project.out), &GenSettings::resolve(&project))
        .into_keys()
        .next()
        .unwrap();
    before_generating(&project, &runner, &[one]);
    assert!(crate::store::read_generation(&project.out) > before);
    assert!(released(&project.out), "the release followed the criteria");

    let doc = dir.join("docs/catalog.md");
    let text = crate::vfs::read_to_string(&doc).unwrap();
    crate::vfs::write(&doc, format!("{text}\nThe Catalog names every Customer.\n")).unwrap();
    let (report, _) = build(&project, &runner);
    assert!(report.converged(), "{}", report.verdict);
    assert!(!released(&project.out), "new intent needs a new approval");
    crate::vfs::remove_dir_all(&dir).ok();
}
