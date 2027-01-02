use super::*;
use crate::automexia::connections::direct_openssh::prepare_literal_direct_openssh_typed;
use automexia_devops_ssh::ConnectionMetadata;

fn library(names: &[&str]) -> ConnectionLibraryDocument {
    let mut library = ConnectionLibraryDocument::default();
    for (index, name) in names.iter().enumerate() {
        let host = format!("host-{index}.example.com");
        let prepared = prepare_literal_direct_openssh_typed(&host, "ops", "").unwrap();
        let (expected, profile) =
            save_edit(&library, None, prepared.profile(), name, Vec::new()).unwrap();
        assert_eq!(expected, None);
        library.profiles.profiles.push(profile);
    }
    library
}

fn servers(names: &[&str]) -> Vec<SavedServer> {
    saved_servers(&library(names), &MetadataDocument::default())
}

fn found<'a>(matched: NameMatch<'a>) -> (&'static str, Vec<&'a str>) {
    match matched {
        NameMatch::Exact(server) => ("exact", vec![&server.name]),
        NameMatch::Partial(server) => ("partial", vec![&server.name]),
        NameMatch::Several(servers) => (
            "several",
            servers.iter().map(|server| server.name.as_str()).collect(),
        ),
        NameMatch::Unknown => ("unknown", Vec::new()),
    }
}

#[test]
fn a_full_name_wins_over_every_shorter_match() {
    let servers = servers(&["web", "web-01", "web-02", "Data Base", "eu web"]);
    assert_eq!(found(find(&servers, "web")), ("exact", vec!["web"]));
    assert_eq!(found(find(&servers, "WEB-01")), ("exact", vec!["web-01"]));
    assert_eq!(
        found(find(&servers, &servers[0].id)),
        ("exact", vec![servers[0].name.as_str()])
    );
    assert_eq!(
        found(find(&servers, "web-")),
        ("several", vec!["web-01", "web-02"])
    );
    assert_eq!(found(find(&servers, "web-02")), ("exact", vec!["web-02"]));
    // The start of a name, then the start of a word in it.
    assert_eq!(found(find(&servers, "da")), ("partial", vec!["Data Base"]));
    assert_eq!(found(find(&servers, "ba")), ("partial", vec!["Data Base"]));
    assert_eq!(found(find(&servers, "eu")), ("partial", vec!["eu web"]));
    // The middle of a word is a coincidence, not a name.
    assert_eq!(found(find(&servers, "ase")), ("unknown", vec![]));
    assert_eq!(found(find(&servers, "")), ("unknown", vec![]));
}

#[test]
fn an_address_never_opens_a_server_with_a_similar_name() {
    let servers = servers(&["db.example.com-old", "10", "web"]);
    for typed in [
        "db.example.com",
        "10.0.0.1",
        "ops@web",
        "web:22",
        "ssh://web",
        "db.",
    ] {
        assert_eq!(found(find(&servers, typed)), ("unknown", vec![]), "{typed}");
    }
    assert_eq!(
        found(find(&servers, "db.example.com-old")),
        ("exact", vec!["db.example.com-old"])
    );
}

#[test]
fn names_that_differ_only_in_case_are_told_apart() {
    let servers = servers(&["Web", "web", "WEB"]);
    assert_eq!(found(find(&servers, "web")), ("exact", vec!["web"]));
    assert_eq!(found(find(&servers, "wEb")).0, "several");
}

#[test]
fn the_list_follows_use_then_favorites_then_names() {
    let mut library = library(&["delta", "alpha", "charlie", "bravo"]);
    library.profiles.profiles[2].favorite = true;
    let mut metadata = MetadataDocument::default();
    metadata.connections.push(ConnectionMetadata {
        connection_id: saved_profile_id(&library.profiles.profiles[0]),
        display_name: Some("renamed".into()),
        tags: vec!["Production".into(), "eu".into()],
        favorite: false,
        last_used_at_ms: Some(5),
    });
    let servers = saved_servers(&library, &metadata);
    assert_eq!(
        servers
            .iter()
            .map(|server| server.name.as_str())
            .collect::<Vec<_>>(),
        ["renamed", "charlie", "alpha", "bravo"]
    );
    assert!(servers[0].production && !servers[1].production);
    assert_eq!(servers[0].tags, ["Production", "eu"]);
    assert_eq!(servers[0].last_used_at_ms, Some(5));
    assert_eq!(servers[0].index, Some(0));
}

#[test]
fn saving_again_raises_the_revision_and_never_reuses_an_identifier() {
    let mut library = library(&["one", "two"]);
    let ids = library
        .profiles
        .profiles
        .iter()
        .map(|profile| profile.id.clone())
        .collect::<Vec<_>>();
    assert_ne!(ids[0], ids[1]);
    let prepared =
        prepare_literal_direct_openssh_typed("new.example.com", "", "22").unwrap();
    let original = library.profiles.profiles[0].clone();
    let (expected, next) = save_edit(
        &library,
        Some(&original),
        prepared.profile(),
        "one",
        Vec::new(),
    )
    .unwrap();
    assert_eq!(expected, Some(original.revision));
    assert_eq!(next.revision, original.revision + 1);
    assert_eq!(next.id, original.id);
    assert_eq!(next.public_target, "new.example.com:22");

    let mut last = original;
    last.revision = u64::MAX;
    assert_eq!(
        save_edit(&library, Some(&last), prepared.profile(), "one", Vec::new()),
        Err(BuildError::RevisionLimit)
    );
    let template = library.profiles.profiles[0].clone();
    library.profiles.profiles = (0..MAX_PROFILES)
        .map(|index| ConnectionProfileV1 {
            id: format!("imported-{index}"),
            ..template.clone()
        })
        .collect();
    assert_eq!(
        save_edit(&library, None, prepared.profile(), "more", Vec::new()),
        Err(BuildError::Full)
    );
}
