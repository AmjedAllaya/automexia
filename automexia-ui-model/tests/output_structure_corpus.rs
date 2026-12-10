//! Reviewed annotation of real-shaped tool output.
//!
//! Each `fixtures/output_structure/*.txt` file is a screen of fictional output
//! from one kind of tool; the matching `.golden` file is exactly what the
//! engine is expected to report for it. The engine knows no tool by name, so
//! these corpora are evidence that its *shape* rules generalise, and the
//! goldens make every behaviour change visible in review.
//!
//! Regenerate after an intentional rule change with
//! `AUTOMEXIA_UPDATE_GOLDEN=1 cargo test -p automexia-ui-model --test output_structure_corpus`
//! and review the diff.

use automexia_ui_model::output_structure::{
    annotate, Analyzer, Field, LineKind, MAX_FIELDS_PER_ROW,
};
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/output_structure")
}

fn corpora() -> Vec<(String, String)> {
    let mut found: Vec<_> = std::fs::read_dir(fixtures())
        .expect("fixture directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "txt"))
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&path).expect("utf-8 fixture"))
        })
        .collect();
    found.sort();
    found
}

fn analyze(rows: &[&str]) -> Analyzer {
    let mut analyzer = Analyzer::new();
    for row in rows {
        analyzer.push_row(row);
    }
    analyzer.finish();
    analyzer
}

fn assert_well_formed(text: &str, fields: &[Field]) {
    assert!(fields.len() <= MAX_FIELDS_PER_ROW, "{text:?}");
    let mut previous_end = 0;
    for field in fields {
        let (start, end) = (field.start as usize, field.end as usize);
        assert!(start < end, "empty field in {text:?}: {field:?}");
        assert!(start >= previous_end, "unsorted/overlapping in {text:?}");
        assert!(end <= text.len(), "out of bounds in {text:?}");
        assert!(
            text.is_char_boundary(start) && text.is_char_boundary(end),
            "splits a character in {text:?}"
        );
        previous_end = end;
    }
}

fn render(input: &str) -> String {
    let rows: Vec<&str> = input.lines().collect();
    let analyzer = analyze(&rows);
    let mut out = String::new();
    for (index, row) in rows.iter().enumerate() {
        let fields = analyzer.fields(index);
        assert_well_formed(row, fields);
        out.push_str(&format!(
            "{:?}\t{}\n",
            analyzer.kind(index),
            annotate(row, fields)
        ));
    }
    out
}

#[test]
fn corpora_match_their_reviewed_annotations() {
    let update = std::env::var_os("AUTOMEXIA_UPDATE_GOLDEN").is_some();
    let corpora = corpora();
    assert!(
        corpora.len() >= 12,
        "the corpus is the evidence for the rules: found {}",
        corpora.len()
    );
    let mut checked_rows = 0;
    for (name, input) in &corpora {
        let actual = render(input);
        checked_rows += actual.lines().count();
        let golden = fixtures().join(format!("{name}.golden"));
        if update {
            std::fs::write(&golden, &actual).expect("write golden");
            continue;
        }
        let expected = std::fs::read_to_string(&golden).unwrap_or_else(|_| {
            panic!("missing golden for {name}; run with AUTOMEXIA_UPDATE_GOLDEN=1")
        });
        assert_eq!(
            actual, expected,
            "{name}: annotation changed; review and re-bless if intended"
        );
    }
    assert!(checked_rows > 150, "{checked_rows} rows");
}

#[test]
fn prose_is_left_alone() {
    let corpora = corpora();
    let (_, prose) = corpora
        .iter()
        .find(|(name, _)| name == "prose")
        .expect("prose corpus");
    let rows: Vec<&str> = prose.lines().collect();
    assert!(rows.len() >= 6);
    let analyzer = analyze(&rows);
    for (index, row) in rows.iter().enumerate() {
        assert!(
            analyzer.fields(index).is_empty(),
            "ordinary sentence was decorated: {}",
            annotate(row, analyzer.fields(index))
        );
    }
}

fn roles(input: &str, row: usize) -> Vec<(String, &'static str)> {
    let rows: Vec<&str> = input.lines().collect();
    let analyzer = analyze(&rows);
    analyzer
        .fields(row)
        .iter()
        .map(|field| {
            (
                rows[row][field.start as usize..field.end as usize].to_owned(),
                field.role.id(),
            )
        })
        .collect()
}

fn corpus(name: &str) -> String {
    corpora()
        .into_iter()
        .find(|(candidate, _)| candidate == name)
        .unwrap_or_else(|| panic!("corpus {name}"))
        .1
}

#[test]
fn the_package_manager_screenshot_rows_read_as_structure_not_as_apt() {
    let apt = corpus("apt");
    let rows: Vec<&str> = apt.lines().collect();
    let analyzer = analyze(&rows);
    let find = |needle: &str| {
        rows.iter()
            .position(|row| row.contains(needle))
            .unwrap_or_else(|| panic!("row {needle}"))
    };
    // A bare `Name:` line over indented content is a heading.
    assert_eq!(analyzer.kind(find("Upgrading:")), LineKind::Heading);
    assert_eq!(analyzer.kind(find("Summary:")), LineKind::Heading);
    // Plain tokens under a heading are list items.
    assert_eq!(
        analyzer.kind(find("cloud-init cloud-init-base")),
        LineKind::Items
    );
    // `Label: value` facts, with sizes and quiet zeroes.
    let summary = roles(&apt, find("Upgrading: 12"));
    assert!(summary.contains(&("12".into(), "number")));
    assert!(summary.contains(&("0".into(), "zero")));
    let size = roles(&apt, find("Download size"));
    assert_eq!(size[0], ("Download size:".into(), "label"));
    assert!(size.contains(&("2707 kB".into(), "size")));
    // Subject beside version, whatever the tool prints around it.
    let unpack = roles(&apt, find("Unpacking tar"));
    assert_eq!(unpack[0], ("Unpacking".into(), "phase"));
    assert!(unpack.contains(&("tar".into(), "subject")));
    assert!(unpack.contains(&("1.35+dfsg-4ubuntu0.5".into(), "version")));
    // A confirmation prompt marks its choice group.
    let prompt = roles(&apt, find("Continue? [Y/n] y"));
    assert!(prompt.contains(&("[Y/n]".into(), "prompt")));
}

#[test]
fn the_same_shapes_work_for_tools_the_engine_has_never_heard_of() {
    // Invented tool, invented verbs: only shapes matter.
    let invented = "\
Frobnicating gizmo v3.1.4 (/srv/work/gizmo)
Frobnicating sprocket v0.9.0 (/srv/work/sprocket)
Frobnicating widget v2.0.1 (/srv/work/widget)
Report:
  Total time: 4.2s
  Artifacts: 3 (12 MB)
  Failures: 0
";
    let first = roles(invented, 0);
    assert_eq!(first[0], ("Frobnicating".into(), "phase"));
    assert!(first.contains(&("gizmo".into(), "subject")));
    assert!(first.contains(&("v3.1.4".into(), "version")));
    assert!(first.contains(&("/srv/work/gizmo".into(), "path")));
    let rows: Vec<&str> = invented.lines().collect();
    let analyzer = analyze(&rows);
    assert_eq!(analyzer.kind(3), LineKind::Heading);
    assert!(roles(invented, 4).contains(&("4.2s".into(), "duration")));
    assert!(roles(invented, 5).contains(&("12 MB".into(), "size")));
    assert!(roles(invented, 6).contains(&("0".into(), "zero")));
}

#[test]
fn analysis_is_independent_of_terminal_padding() {
    // Rows reach the engine padded with spaces to the terminal width.
    for (name, input) in corpora() {
        let rows: Vec<&str> = input.lines().collect();
        let padded: Vec<String> = rows
            .iter()
            .map(|row| format!("{row}{}", " ".repeat(200)))
            .collect();
        let padded_refs: Vec<&str> = padded.iter().map(String::as_str).collect();
        let plain = analyze(&rows);
        let wide = analyze(&padded_refs);
        for (index, row) in rows.iter().enumerate() {
            assert_eq!(
                plain.fields(index),
                wide.fields(index),
                "{name} row {index}: {row:?}",
            );
            assert_eq!(plain.kind(index), wide.kind(index), "{name} row {index}");
        }
    }
}
