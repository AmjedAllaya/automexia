use super::*;

#[test]
fn color_favorites_are_exact_bounded_deduplicated_and_do_not_change_config() {
    let mut prefs = UserPreferences::default();
    for value in 0..40 {
        prefs.remember_color([value, 20, 30, value]);
    }
    assert_eq!(prefs.color_favorites.len(), 16);
    assert_eq!(prefs.color_favorites[0], [39, 20, 30, 39]);
    assert_eq!(prefs.color_favorites[15], [24, 20, 30, 24]);
    prefs.remember_color([30, 20, 30, 30]);
    assert_eq!(prefs.color_favorites.len(), 16);
    assert_eq!(prefs.color_favorites[0], [30, 20, 30, 30]);
    prefs.forget_color([30, 20, 30, 30]);
    assert_eq!(prefs.color_favorites.len(), 15);
    let base = Config::default();
    assert_eq!(prefs.apply_to(&base).colors, base.colors);
    assert_eq!(parse_snapshot(&serialize(&prefs).unwrap()).unwrap(), prefs);
}

#[test]
fn recent_colors_keep_the_newest_first_without_touching_saved_colors() {
    let mut prefs = UserPreferences::default();
    prefs.remember_color([1, 1, 1, 255]);
    assert!(prefs.remember_recent_color([2, 2, 2, 255]));
    assert!(!prefs.remember_recent_color([2, 2, 2, 255]));
    assert!(prefs.remember_recent_color([3, 3, 3, 255]));
    assert!(prefs.remember_recent_color([2, 2, 2, 255]));
    assert_eq!(prefs.recent_colors, [[2, 2, 2, 255], [3, 3, 3, 255]]);
    assert_eq!(prefs.color_favorites, [[1, 1, 1, 255]]);
    for value in 10..40 {
        assert!(prefs.remember_recent_color([value, 0, 0, 255]));
    }
    assert_eq!(prefs.recent_colors.len(), MAX_RECENT_COLORS);
    assert_eq!(prefs.recent_colors[0], [39, 0, 0, 255]);
    assert_eq!(parse_snapshot(&serialize(&prefs).unwrap()).unwrap(), prefs);
}

#[test]
fn recent_colors_are_bounded_unique_and_need_the_current_schema() {
    for body in ["[[1,2,3,255],[1,2,3,255]]", "[[1,2,3]]", "[[1,2,3,256]]"] {
        assert!(parse_snapshot(
            format!("schema-version = {SCHEMA_VERSION}\nrecent-colors = {body}")
                .as_bytes()
        )
        .is_err());
    }
    let too_many = UserPreferences {
        recent_colors: (0..17).map(|v| [v, 0, 0, 255]).collect(),
        ..Default::default()
    };
    assert!(serialize(&too_many).is_err());
    let recent = b"schema-version = 17\nrecent-colors = [[1,2,3,255]]";
    assert!(parse_version17_snapshot(recent).is_err());
    assert!(parse_version16_snapshot(
        b"schema-version = 16\nrecent-colors = [[1,2,3,255]]"
    )
    .is_err());
}

#[test]
fn recent_colors_import_v17_without_rewriting_it() {
    let root = tempfile::tempdir().unwrap();
    let state = ensure_state_root(root.path()).unwrap();
    let old = b"schema-version = 17\nfont-size = 19.0\ncolor-favorites = [[1,2,3,255]]\n";
    persist_bytes(&state, &state.join(VERSION17_PRIMARY_FILE), old).unwrap();
    let loaded = load_from_root(root.path());
    assert_eq!(loaded.source, PreferenceSource::Version17);
    assert!(loaded.preferences.recent_colors.is_empty());
    let mut prefs = loaded.preferences;
    assert!(prefs.remember_recent_color([4, 5, 6, 255]));
    write_to_root(root.path(), &prefs).unwrap();
    let reloaded = load_from_root(root.path());
    assert_eq!(reloaded.source, PreferenceSource::Primary);
    assert_eq!(reloaded.preferences, prefs);
    assert_eq!(reloaded.preferences.color_favorites, [[1, 2, 3, 255]]);
    // The predecessor stays byte-for-byte available for a rollback.
    assert_eq!(fs::read(state.join(VERSION17_PRIMARY_FILE)).unwrap(), old);

    let invalid = tempfile::tempdir().unwrap();
    let state = ensure_state_root(invalid.path()).unwrap();
    persist_bytes(
        &state,
        &state.join(VERSION17_PREVIOUS_FILE),
        b"schema-version=99",
    )
    .unwrap();
    assert!(write_to_root(invalid.path(), &UserPreferences::default()).is_err());
    assert!(!primary_path(invalid.path()).exists());
}

#[test]
fn color_favorites_migrate_v11_without_rewriting_rollback_and_recover_previous() {
    let root = tempfile::tempdir().unwrap();
    let state = ensure_state_root(root.path()).unwrap();
    let old = b"schema-version = 11\nfont-size = 19.0\n[visual.window-controls]\nstyle = 'glass'\n";
    persist_bytes(&state, &state.join(VERSION11_PRIMARY_FILE), old).unwrap();
    let loaded = load_from_root(root.path());
    assert_eq!(loaded.source, PreferenceSource::Version11);
    assert!(loaded.preferences.color_favorites.is_empty());
    let mut prefs = loaded.preferences;
    prefs.remember_color([1, 2, 3, 4]);
    write_to_root(root.path(), &prefs).unwrap();
    assert_eq!(load_from_root(root.path()).preferences, prefs);
    assert_eq!(fs::read(state.join(VERSION11_PRIMARY_FILE)).unwrap(), old);
    let first = prefs.clone();
    prefs.remember_color([5, 6, 7, 255]);
    write_to_root(root.path(), &prefs).unwrap();
    fs::write(primary_path(root.path()), b"broken = [").unwrap();
    let recovered = load_from_root(root.path());
    assert_eq!(recovered.source, PreferenceSource::Previous);
    assert_eq!(recovered.preferences, first);
    assert!(
        write_to_root(root.path(), &prefs).is_err(),
        "do not overwrite a corrupt current snapshot"
    );
}

#[test]
fn color_favorites_reject_duplicates_overflow_malformed_and_legacy_injection() {
    for body in [
        "[[1,2,3]]",
        "[[256,2,3,4]]",
        "[[1,2,3,4],[1,2,3,4]]",
        "['#123456']",
    ] {
        assert!(parse_version12_snapshot(
            format!("schema-version = 12\ncolor-favorites = {body}").as_bytes()
        )
        .is_err());
        assert!(parse_snapshot(
            format!("schema-version = {SCHEMA_VERSION}\ncolor-favorites = {body}")
                .as_bytes()
        )
        .is_err());
    }
    let prefs = UserPreferences {
        color_favorites: (0..17).map(|v| [v, 0, 0, 255]).collect(),
        ..UserPreferences::default()
    };
    assert!(serialize(&prefs).is_err());
    for (version, parser) in [
        (
            11,
            parse_version11_snapshot
                as fn(&[u8]) -> Result<UserPreferences, PreferenceError>,
        ),
        (10, parse_version10_snapshot),
        (9, parse_version9_snapshot),
        (8, parse_version8_snapshot),
        (7, parse_version7_snapshot),
        (6, parse_version6_snapshot),
        (5, parse_version5_snapshot),
    ] {
        assert!(parser(
            format!("schema-version = {version}\ncolor-favorites = []").as_bytes()
        )
        .is_err());
    }
}

#[test]
fn color_favorites_async_writer_coalesces_latest_value() {
    let root = tempfile::tempdir().unwrap();
    let mut writer = PreferenceWriter::new(root.path().to_path_buf());
    let mut prefs = UserPreferences::default();
    for value in 0..35 {
        prefs.remember_color([value, 100, 200, 255]);
        assert_ne!(writer.submit(prefs.clone()), 0);
    }
    assert!(writer.flush(Duration::from_secs(10)));
    assert_eq!(
        load_from_root(root.path()).preferences.color_favorites,
        prefs.color_favorites
    );
    assert_eq!(writer.maximum_pending_depth(), 1);
    assert!(writer.shutdown(Duration::from_secs(10)));
}
