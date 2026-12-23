//! Journeys through the deployments that wait.

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::text;
use serde_json::json;

use super::model::{Effect, Mode, Model, Notice};
use super::{perform, view};
use crate::azure::fixtures::Fake as Azure;
use crate::deployments;
use crate::fixtures::Fake;
use crate::forge::{Source, Verb};
use crate::gitlab::fixtures::Fake as GitLab;
use crate::inbox::seconds;

fn now() -> u64 {
    seconds("2026-12-23T09:00:00Z")
}

fn screen(model: &mut Model) -> String {
    let frame = view::render(model, 80, 24, now());
    assert_eq!(frame.lines.len(), 24);
    frame.lines.iter().map(text).collect::<Vec<_>>().join("\n")
}

fn press(model: &mut Model, sources: &[Source], keys: &[Key]) {
    for key in keys {
        screen(model);
        if let Some(effect) = model.key(key) {
            perform(model, sources, &effect);
        }
    }
}

fn said(model: &Model) -> &str {
    match &model.notice {
        Some(Notice::Info(said) | Notice::Error(said)) => said,
        None => "",
    }
}

#[test]
fn a_waiting_deployment_is_approved_only_after_yes() {
    let host = Fake::default();
    let sources = [host.source("")];
    let mut model = Model::default();
    perform(&mut model, &sources, &Effect::Reload);
    press(&mut model, &sources, &[Key::Char('d')]);
    assert_eq!(model.mode, Mode::Deployments, "{:?}", model.notice);
    let list = screen(&mut model);
    for part in [
        "Reviews · deployments",
        "1 waiting for your approval",
        "▸ Release: Ship 1.2 to production",
        "acme/web · main · dana · 2h",
        // The list's three repositories and the one GitHub asked about.
        "Looked at 4 repositories",
    ] {
        assert!(list.contains(part), "{part}\n{list}");
    }
    // One this person may not approve is not offered.
    assert!(!list.contains("staging"), "{list}");

    press(&mut model, &sources, &[Key::Char('a')]);
    let asked = screen(&mut model);
    let question = "Approve Release: Ship 1.2 to production in acme/web? y / n";
    assert!(asked.contains(question), "{asked}");
    press(&mut model, &sources, &[Key::Char('n')]);
    assert!(host.sent.lock().is_ok_and(|sent| sent.is_empty()));

    for (key, state, done) in
        [('a', "approved", "Approved"), ('x', "rejected", "Rejected")]
    {
        press(&mut model, &sources, &[Key::Char(key), Key::Char('y')]);
        let sent = host
            .sent
            .lock()
            .map(|sent| sent.clone())
            .unwrap_or_default();
        let (path, body) = sent.last().cloned().unwrap_or_default();
        let wanted = "POST repos/acme/web/actions/runs/900/pending_deployments";
        assert_eq!(path, wanted);
        let body: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        let wanted = json!({"environment_ids": [7], "state": state, "comment": ""});
        assert_eq!(body, wanted);
        assert!(said(&model).starts_with(done), "{}", said(&model));
    }

    press(&mut model, &sources, &[Key::Escape]);
    assert_eq!(model.mode, Mode::Inbox);
}

#[test]
fn every_service_is_asked_and_answered_in_its_own_way() {
    let github = Fake::default();
    let gitlab = GitLab::default();
    let azure = Azure::default();
    let sources = [github.source(""), gitlab.source(), azure.source()];
    let mut model = Model::default();
    perform(&mut model, &sources, &Effect::Reload);
    press(&mut model, &sources, &[Key::Char('d')]);
    let waiting = &model.deploys.waiting;
    assert!(waiting.problems.is_empty(), "{:?}", waiting.problems);
    let names: Vec<_> = waiting.deployments.iter().map(|one| one.name()).collect();
    // The longest waiting first; what is no longer pending is left out.
    assert_eq!(
        names,
        [
            "Shop 20261223.1: Check the basket first.",
            "Release: Ship 1.2 to production",
            "publish to live",
        ]
    );

    press(&mut model, &sources, &[Key::Char('a'), Key::Char('y')]);
    let sent = azure.sent();
    let (verb, path, body) = sent.last().cloned().expect("a decision");
    assert_eq!(verb, Verb::Patch);
    assert_eq!(path, "Web%20Shop/_apis/pipelines/approvals");
    assert_eq!(
        body,
        json!([{"approvalId": "0a1b-2c3d", "status": "approved"}])
    );

    press(
        &mut model,
        &sources,
        &[Key::Char('G'), Key::Char('x'), Key::Char('y')],
    );
    let sent = gitlab
        .sent
        .lock()
        .map(|sent| sent.clone())
        .unwrap_or_default();
    let (path, body) = sent.last().cloned().unwrap_or_default();
    let wanted = "POST projects/acme%2Ftools%2Fweb/deployments/55/approval";
    assert_eq!(path, wanted);
    assert_eq!(body, r#"{"status":"rejected"}"#);
}

#[test]
fn the_repository_of_this_folder_is_looked_at_first() {
    let setup = crate::trial::tests::setup(&[]);
    let set = std::process::Command::new("git")
        .args([
            "remote",
            "set-url",
            "origin",
            "https://github.com/acme/web.git",
        ])
        .current_dir(&setup.clone)
        .status();
    assert!(set.is_ok_and(|status| status.success()));
    let sources = [Fake::default().source("")];
    // With nothing in the list, the folder and the notifications remain.
    let found = deployments::load(&sources, &[], Some(&setup.clone)).expect("asked");
    assert_eq!(found.looked, 2);
    assert_eq!(found.deployments.len(), 1);

    let nowhere = deployments::load(&sources, &[], None).expect("asked");
    assert_eq!((nowhere.looked, nowhere.deployments.len()), (1, 0));
    assert!(deployments::load(&[], &[], None).is_err());
}
