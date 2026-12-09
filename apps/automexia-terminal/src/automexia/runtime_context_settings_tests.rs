use super::*;

fn enabled_state() -> RuntimeState {
    let mut result = state();
    result.installed.insert(devops::ID.into());
    result
}

fn request_for(state: &mut RuntimeState) -> RefreshRequest {
    let facts = session(51, "fixture");
    let capsule_revision = state.capsule_revision(&facts);
    RefreshRequest {
        context_revision: state.context_revision,
        scope: state.discovery_scope(),
        operation_id: OperationId::new(99),
        source_revision: source_revision(&facts),
        session: facts,
        capsule_revision,
        cancellation: CancellationToken::default(),
        completion: None,
    }
}

#[test]
fn feature_disable_preserves_membership_but_cancels_discovery_and_cached_context() {
    let mut state = enabled_state();
    let request = request_for(&mut state);
    assert!(register(&mut state, &request));
    put(&mut state, request.session.clone(), 7, snapshot("fixture"));
    assert!(state.set_context_status_enabled(false).unwrap());
    assert!(state.installed.contains(devops::ID));
    assert!(!state.context_status_enabled());
    assert!(state.git_status_enabled());
    assert!(request.cancellation.is_cancelled());
    assert!(state.pending.is_empty());
    assert!(state.capsules.is_empty());
    assert!(state.devops_snapshot(51).is_none());
}

#[test]
fn git_only_scope_cancels_old_work_and_remains_admitted() {
    let mut state = enabled_state();
    let old = request_for(&mut state);
    assert!(register(&mut state, &old));

    assert!(state.set_context_status_enabled(false).unwrap());
    assert!(old.cancellation.is_cancelled());
    assert!(!state.context_status_enabled());
    assert!(state.git_status_enabled());
    assert!(!state.accepts_refresh(&old));

    let git_only = request_for(&mut state);
    assert_eq!(
        git_only.scope,
        DiscoveryScope {
            devops: false,
            git: true,
            ..Default::default()
        }
    );
    assert!(register(&mut state, &git_only));
    assert!(state.accepts_refresh(&git_only));

    assert!(state.set_git_status_enabled(false).unwrap());
    assert!(git_only.cancellation.is_cancelled());
    assert!(!state.discovery_scope().any());
    assert!(!state.accepts_refresh(&git_only));
}

#[test]
fn disabling_git_keeps_general_devops_discovery_without_reusing_old_results() {
    let mut state = enabled_state();
    let old = request_for(&mut state);
    assert!(register(&mut state, &old));
    assert!(state.set_git_status_enabled(false).unwrap());
    assert!(old.cancellation.is_cancelled());
    assert!(state.context_status_enabled());
    assert!(!state.git_status_enabled());
    assert!(!state.accepts_refresh(&old));

    let devops_only = request_for(&mut state);
    assert_eq!(
        devops_only.scope,
        DiscoveryScope {
            devops: true,
            git: false,
            ..Default::default()
        }
    );
    assert!(register(&mut state, &devops_only));
    assert!(state.accepts_refresh(&devops_only));
}

#[test]
fn disabled_feature_rejects_admission_without_registering_work() {
    let mut state = enabled_state();
    state.set_context_status_enabled(false).unwrap();
    state.set_git_status_enabled(false).unwrap();
    let request = request_for(&mut state);
    assert!(!register(&mut state, &request));
    assert!(request.cancellation.is_cancelled());
    assert!(state.pending.is_empty());
}

#[test]
fn removed_extension_is_not_reactivated_by_an_enabled_preference() {
    let mut state = state();
    state.installed.clear();
    state.set_context_status_enabled(true).unwrap();
    let request = request_for(&mut state);
    assert!(!state.context_status_enabled());
    assert!(!state.git_status_enabled());
    assert!(!register(&mut state, &request));
    assert!(state.installed.is_empty());
}

#[test]
fn reenable_does_not_admit_a_request_captured_before_disable() {
    let mut state = enabled_state();
    let old = request_for(&mut state);
    let revision = state.context_revision;
    state.set_context_status_enabled(false).unwrap();
    state.set_context_status_enabled(true).unwrap();
    assert!(state.context_revision > revision);
    assert!(!register(&mut state, &old));
    assert!(old.cancellation.is_cancelled());
    let current = request_for(&mut state);
    assert!(register(&mut state, &current));
    assert!(state.accepts_refresh(&current));
    assert!(!state.accepts_refresh(&old));
}

#[test]
fn obsolete_context_generation_cannot_publish_progress() {
    let mut state = enabled_state();
    let request = request_for(&mut state);
    assert!(register(&mut state, &request));
    state.context_revision += 1;
    assert!(!state.put_devops_progress(&request, &snapshot("stale")));
    assert!(!state.accepts_refresh(&request));
    assert!(state.devops_snapshot(51).is_none());
}

#[test]
fn context_revision_exhaustion_fails_closed_without_wrapping() {
    let mut state = enabled_state();
    state.context_status_preference = false;
    state.context_revision = u64::MAX;
    assert_eq!(
        state.set_context_status_enabled(true),
        Err(ContextStatusError::RevisionExhausted)
    );
    assert!(!state.context_status_enabled());
    assert!(!state.git_status_enabled());
    assert_eq!(state.context_revision, u64::MAX);
}

#[test]
fn the_changes_marker_is_off_by_default_and_changing_it_invalidates_old_work() {
    use rio_backend::config::presentation::GitChangesMarker;

    let mut state = enabled_state();
    let old = request_for(&mut state);
    assert_eq!(old.scope.git_changes, GitChangesMarker::Off);
    assert!(register(&mut state, &old));
    put(&mut state, old.session.clone(), 7, snapshot("fixture"));

    // Choosing the same value is not a change and cancels nothing.
    assert_eq!(state.set_git_changes_marker(GitChangesMarker::Off), Ok(false));
    assert!(!old.cancellation.is_cancelled());

    let revision = state.context_revision;
    assert_eq!(
        state.set_git_changes_marker(GitChangesMarker::Tracked),
        Ok(true)
    );
    assert!(state.context_revision > revision);
    assert!(old.cancellation.is_cancelled());
    assert!(!state.accepts_refresh(&old));
    assert!(state.pending.is_empty());
    assert!(
        state.devops_snapshot(51).is_none(),
        "a snapshot made without the marker must not be shown as if it had been checked"
    );
    // Membership and the other switches are untouched.
    assert!(state.installed.contains(devops::ID));
    assert!(state.context_status_enabled());
    assert!(state.git_status_enabled());

    let current = request_for(&mut state);
    assert_eq!(current.scope.git_changes, GitChangesMarker::Tracked);
    assert!(register(&mut state, &current));
    assert!(state.accepts_refresh(&current));

    assert_eq!(state.set_git_changes_marker(GitChangesMarker::All), Ok(true));
    assert!(current.cancellation.is_cancelled());
    assert_eq!(state.set_git_changes_marker(GitChangesMarker::Off), Ok(true));
    assert_eq!(state.discovery_scope().git_changes, GitChangesMarker::Off);
}

#[test]
fn the_changes_marker_only_applies_while_the_git_tag_is_enabled() {
    use rio_backend::config::presentation::GitChangesMarker;

    let mut state = enabled_state();
    state
        .set_git_changes_marker(GitChangesMarker::Tracked)
        .unwrap();
    assert_eq!(
        state.discovery_scope().git_changes,
        GitChangesMarker::Tracked
    );

    state.set_git_status_enabled(false).unwrap();
    assert_eq!(
        state.discovery_scope().git_changes,
        GitChangesMarker::Off,
        "turning the branch tag off must also stop running git"
    );
    // The choice is remembered, not lost.
    state.set_git_status_enabled(true).unwrap();
    assert_eq!(
        state.discovery_scope().git_changes,
        GitChangesMarker::Tracked
    );

    // Nothing is discovered, so nothing may ask for a process, without the
    // extension or while it is not installed.
    state.installed.clear();
    assert_eq!(state.discovery_scope().git_changes, GitChangesMarker::Off);
    assert!(!state.discovery_scope().any());
}

#[test]
fn changes_marker_revision_exhaustion_fails_closed_without_wrapping() {
    use rio_backend::config::presentation::GitChangesMarker;

    let mut state = enabled_state();
    state.context_revision = u64::MAX;
    assert_eq!(
        state.set_git_changes_marker(GitChangesMarker::All),
        Err(ContextStatusError::RevisionExhausted)
    );
    assert_eq!(state.git_changes_preference, GitChangesMarker::Off);
    assert!(!state.context_status_enabled());
    assert!(!state.git_status_enabled());
    assert_eq!(state.discovery_scope().git_changes, GitChangesMarker::Off);
    assert_eq!(state.context_revision, u64::MAX);
}

mod attach_changes {
    use super::*;
    use crate::automexia::git_changes::{Checker, Outcome, StatusRunner};
    use rio_backend::config::presentation::GitChangesMarker;
    use std::cell::{Cell, RefCell};
    use std::path::{Path, PathBuf};

    struct Recording {
        outcome: Outcome,
        calls: Cell<usize>,
        last: RefCell<Option<(PathBuf, GitChangesMarker)>>,
    }

    impl Recording {
        fn answering(outcome: Outcome) -> Checker<Self> {
            Checker::new(Self {
                outcome,
                calls: Cell::new(0),
                last: RefCell::new(None),
            })
        }
    }

    impl StatusRunner for Recording {
        fn run(
            &self,
            directory: &Path,
            marker: GitChangesMarker,
            _cancellation: &CancellationToken,
        ) -> (Outcome, Duration) {
            self.calls.set(self.calls.get() + 1);
            *self.last.borrow_mut() = Some((directory.to_path_buf(), marker));
            (self.outcome, Duration::from_millis(1))
        }
    }

    fn calls(checker: &Checker<Recording>) -> usize {
        checker.runner().calls.get()
    }

    fn request(marker: GitChangesMarker) -> RefreshRequest {
        let mut state = enabled_state();
        state.set_git_changes_marker(marker).unwrap();
        let mut request = request_for(&mut state);
        request.session.cwd = Some(PathBuf::from("/work/repository"));
        request
    }

    fn found() -> DevOpsSnapshot {
        DevOpsSnapshot {
            git_branch: Some("main".into()),
            ..DevOpsSnapshot::default()
        }
    }

    #[test]
    fn it_marks_a_found_repository_once_the_user_asked() {
        for (outcome, expected) in [
            (Outcome::Dirty, Some(true)),
            (Outcome::Clean, Some(false)),
            (Outcome::Failed, None),
            (Outcome::Missing, None),
        ] {
            let checker = Recording::answering(outcome);
            let mut snapshot = found();
            attach_git_changes_with(
                &checker,
                &request(GitChangesMarker::All),
                &mut snapshot,
            );
            assert_eq!(snapshot.git_dirty, expected, "{outcome:?}");
            assert_eq!(calls(&checker), 1);
            assert_eq!(
                checker.runner().last.borrow().clone(),
                Some((PathBuf::from("/work/repository"), GitChangesMarker::All))
            );
        }
    }

    #[test]
    fn it_starts_nothing_unless_every_condition_holds() {
        let checker = Recording::answering(Outcome::Dirty);

        // The marker is off, which is the default.
        let mut snapshot = found();
        attach_git_changes_with(&checker, &request(GitChangesMarker::Off), &mut snapshot);
        assert_eq!(snapshot.git_dirty, None);

        // The branch tag is off, even though the marker is chosen.
        let mut disabled = request(GitChangesMarker::Tracked);
        disabled.scope.git = false;
        let mut snapshot = found();
        attach_git_changes_with(&checker, &disabled, &mut snapshot);
        assert_eq!(snapshot.git_dirty, None);

        // No repository was found, so there is nothing to ask about.
        let mut snapshot = DevOpsSnapshot::default();
        attach_git_changes_with(
            &checker,
            &request(GitChangesMarker::Tracked),
            &mut snapshot,
        );
        assert_eq!(snapshot.git_dirty, None);

        // The session has no folder.
        let mut no_folder = request(GitChangesMarker::Tracked);
        no_folder.session.cwd = None;
        let mut snapshot = found();
        attach_git_changes_with(&checker, &no_folder, &mut snapshot);
        assert_eq!(snapshot.git_dirty, None);

        // A WSL guest's repository is not on this machine's file system.
        let mut guest = request(GitChangesMarker::Tracked);
        guest.session.distro = Some("Guest".into());
        guest.session.shell_name = Some("bash".into());
        guest.session.cwd = Some(PathBuf::from("/home/user/repository"));
        let mut snapshot = found();
        attach_git_changes_with(&checker, &guest, &mut snapshot);
        assert_eq!(snapshot.git_dirty, None);

        // A request that was cancelled while it waited stops before Git.
        let cancelled = request(GitChangesMarker::Tracked);
        cancelled.cancellation.cancel();
        let mut snapshot = found();
        attach_git_changes_with(&checker, &cancelled, &mut snapshot);
        assert_eq!(snapshot.git_dirty, None);

        assert_eq!(calls(&checker), 0, "no process may start in any of these");
    }
}

fn unloaded_state() -> RuntimeState {
    let mut state = state();
    state.installed.clear();
    state.inventory_status = InventoryStatus::Uninitialized;
    state
}

#[test]
fn inventory_admission_keeps_only_one_pending_load() {
    let mut state = unloaded_state();
    assert!(state
        .begin_inventory(CancellationToken::default())
        .is_some());
    assert_eq!(state.inventory_status, InventoryStatus::Loading);
    assert!(state
        .begin_inventory(CancellationToken::default())
        .is_none());
}

#[test]
fn inventory_publication_preserves_preference_published_while_loading() {
    let mut state = unloaded_state();
    let revision = state.begin_inventory(CancellationToken::default()).unwrap();
    state.context_status_preference = false;
    assert!(state.finish_inventory(revision, Some(BTreeSet::from([devops::ID.into()]))));
    assert_eq!(state.inventory_status, InventoryStatus::Ready);
    assert!(state.installed.contains(devops::ID));
    assert!(!state.context_status_enabled());
}

#[test]
fn cancelled_inventory_cannot_publish_membership() {
    let mut state = unloaded_state();
    let token = CancellationToken::default();
    let revision = state.begin_inventory(token.clone()).unwrap();
    token.cancel();
    assert!(!state.finish_inventory(revision, Some(BTreeSet::from([devops::ID.into()]))));
    assert!(state.installed.is_empty());
}

#[test]
fn stale_inventory_revision_cannot_replace_current_snapshot() {
    let mut state = unloaded_state();
    let revision = state.begin_inventory(CancellationToken::default()).unwrap();
    assert!(
        !state.finish_inventory(revision + 1, Some(BTreeSet::from([devops::ID.into()])))
    );
    assert!(state.installed.is_empty());
    assert!(state.finish_inventory(revision, Some(BTreeSet::from([devops::ID.into()]))));
}

#[test]
fn shutdown_retires_inventory_ownership_and_rejects_late_completion() {
    let mut state = unloaded_state();
    let token = CancellationToken::default();
    let revision = state.begin_inventory(token.clone()).unwrap();
    state.stop();
    assert!(token.is_cancelled());
    assert_eq!(state.inventory_status, InventoryStatus::Unavailable);
    assert!(!state.finish_inventory(revision, Some(BTreeSet::from([devops::ID.into()]))));
    assert!(state
        .begin_inventory(CancellationToken::default())
        .is_none());
}

#[test]
fn inventory_revision_exhaustion_is_unavailable_without_wrapping() {
    let mut state = unloaded_state();
    state.inventory_revision = u64::MAX;
    assert!(state
        .begin_inventory(CancellationToken::default())
        .is_none());
    assert_eq!(state.inventory_status, InventoryStatus::Unavailable);
    assert_eq!(state.inventory_revision, u64::MAX);
}

#[test]
fn changed_session_capsule_rejects_queued_registration() {
    let mut state = enabled_state();
    let old = request_for(&mut state);
    let mut changed = old.session.clone();
    changed.cwd = Some("/fixture/replaced-context".into());
    state.capsule_revision(&changed);
    assert!(!register(&mut state, &old));
    assert!(old.cancellation.is_cancelled());
    assert!(state.pending.is_empty());
}

fn register(state: &mut RuntimeState, request: &RefreshRequest) -> bool {
    state.register_refresh(
        request.session.session_id,
        request.operation_id,
        request.capsule_revision,
        request.context_revision,
        request.cancellation.clone(),
    )
}
