//! Pixel evidence for the inline-table look: fictional command output rendered
//! through the production table paint in every built-in theme, at several
//! pane widths and display scales. Set `AUTOMEXIA_TABLE_PREVIEW_DIR` to an
//! existing directory to write the frames as PNG files for review.
use super::*;
use crate::automexia::theme_gallery;
use crate::renderer::table_style::{Rule, TableStyle};
use crate::renderer::ui_theme::{self, UiTheme};
use automexia_ui_model::contrast_ratio;
use automexia_ui_model::tables::CellRole;
use rio_backend::config::colors::term::List;
use rio_backend::config::presentation::TableAppearance;

const CELL_WIDTH: f32 = 9.0;
const CELL_HEIGHT: f32 = 22.0;
const FONT: f32 = 15.0;
const MARGIN: f32 = 8.0;

struct Scene {
    name: &'static str,
    columns: usize,
    /// Rows of cells; the first row is the header.
    rows: &'static [&'static [&'static str]],
    /// Columns a producer right-aligns, as `df`, `ps` and `kubectl top` do.
    right: &'static [usize],
}

/// Pad cells to the widest value of their column with a two-space gutter, the
/// way command-line tools print aligned columns.
fn tabulate(scene: &Scene) -> String {
    let columns = scene.rows[0].len();
    let widths: Vec<usize> = (0..columns)
        .map(|column| {
            scene
                .rows
                .iter()
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    scene
        .rows
        .iter()
        .map(|row| {
            let mut line = String::new();
            for (column, value) in row.iter().enumerate() {
                let pad = widths[column] - value.chars().count();
                if scene.right.contains(&column) {
                    line.push_str(&" ".repeat(pad));
                    line.push_str(value);
                } else {
                    line.push_str(value);
                    if column + 1 < columns {
                        line.push_str(&" ".repeat(pad));
                    }
                }
                if column + 1 < columns {
                    line.push_str("   ");
                }
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const CONTAINERS: &[&[&str]] = &[
    &[
        "CONTAINER ID",
        "IMAGE",
        "COMMAND",
        "CREATED",
        "STATUS",
        "PORTS",
        "NAMES",
    ],
    &[
        "3af0e3249391",
        "registry.example.test/team/broker:v1.2.3",
        "\"/docker-entrypoint.…\"",
        "2 hours ago",
        "Up 2 hours",
        "0.0.0.0:8080->80/tcp, :::8080->80/tcp, 0.0.0.0:8443->443/tcp",
        "web-edge",
    ],
    &[
        "b91c27d4e5a0",
        "postgres:16",
        "\"docker-entrypoint.s…\"",
        "3 days ago",
        "Up 3 days (healthy)",
        "5432/tcp",
        "db",
    ],
    &[
        "7c0d1f2e9a11",
        "redis:7-alpine",
        "\"docker-entrypoint.s…\"",
        "3 days ago",
        "Up 3 days",
        "0.0.0.0:6379->6379/tcp",
        "cache",
    ],
    &[
        "1e2f3a4b5c6d",
        "worker:latest",
        "\"python -m jobs.run\"",
        "5 days ago",
        "Exited (137) 2 days ago",
        "",
        "worker-1",
    ],
    &[
        "9f8e7d6c5b4a",
        "grafana/grafana:10.4.2",
        "\"/run.sh\"",
        "6 days ago",
        "Up 6 days",
        "0.0.0.0:3000->3000/tcp",
        "grafana",
    ],
];

const PODS: &[&[&str]] = &[
    &["NAMESPACE", "NAME", "READY", "STATUS", "RESTARTS", "AGE"],
    &[
        "default",
        "api-7d9f8c6b5d-x2x9z",
        "1/1",
        "Running",
        "0",
        "3d",
    ],
    &[
        "default",
        "api-7d9f8c6b5d-q8w7e",
        "1/1",
        "Running",
        "2 (17h ago)",
        "3d",
    ],
    &[
        "default",
        "batch-migrate-29481",
        "0/1",
        "Completed",
        "0",
        "6h",
    ],
    &[
        "default",
        "worker-5c8d9b7f64-lm2kp",
        "0/1",
        "CrashLoopBackOff",
        "14 (3m ago)",
        "52m",
    ],
    &[
        "kube-system",
        "coredns-76f75df574-8xk2v",
        "1/1",
        "Running",
        "0",
        "21d",
    ],
    &[
        "kube-system",
        "etcd-control-plane",
        "1/1",
        "Running",
        "0",
        "21d",
    ],
    &[
        "monitoring",
        "prometheus-server-6b7c8d9f5-jh4tn",
        "2/2",
        "Running",
        "0",
        "9d",
    ],
    &[
        "monitoring",
        "grafana-5f9d8c7b6-pq3rs",
        "0/1",
        "Pending",
        "0",
        "2m",
    ],
];

const DISK: &[&[&str]] = &[
    &[
        "Filesystem",
        "Type",
        "Size",
        "Used",
        "Avail",
        "Use%",
        "Mounted on",
    ],
    &["/dev/sda2", "ext4", "916G", "412G", "458G", "48%", "/"],
    &[
        "/dev/sda1",
        "vfat",
        "511M",
        "6.1M",
        "505M",
        "2%",
        "/boot/efi",
    ],
    &[
        "tmpfs",
        "tmpfs",
        "16G",
        "1.2M",
        "16G",
        "1%",
        "/run/user/1000",
    ],
    &[
        "/dev/mapper/data",
        "xfs",
        "3.6T",
        "3.3T",
        "300G",
        "92%",
        "/srv/data",
    ],
    &[
        "backup.example.test:/share",
        "nfs4",
        "2.0T",
        "900G",
        "1.1T",
        "45%",
        "/mnt/backup-share",
    ],
];

const PROCESSES: &[&[&str]] = &[
    &[
        "USER", "PID", "%CPU", "%MEM", "VSZ", "RSS", "TTY", "STAT", "START", "TIME",
        "COMMAND",
    ],
    &[
        "root",
        "1",
        "0.0",
        "0.1",
        "169436",
        "11892",
        "?",
        "Ss",
        "Dec09",
        "0:12",
        "/sbin/init splash",
    ],
    &[
        "postgres",
        "1204",
        "1.3",
        "2.4",
        "324512",
        "98744",
        "?",
        "Ss",
        "Dec09",
        "14:03",
        "/usr/lib/postgresql/16/bin/postgres -D /var/lib/postgresql/16/main",
    ],
    &[
        "www-data",
        "2217",
        "0.4",
        "0.8",
        "112308",
        "32660",
        "?",
        "S",
        "08:41",
        "0:07",
        "nginx: worker process",
    ],
    &[
        "deploy",
        "3391",
        "38.2",
        "6.9",
        "2486312",
        "281420",
        "pts/2",
        "Rl+",
        "10:02",
        "4:51",
        "node /srv/app/server.js --port 8080 --inspect=127.0.0.1:9229",
    ],
    &[
        "deploy", "3544", "0.0", "0.0", "10072", "1668", "pts/3", "R+", "10:21", "0:00",
        "ps aux",
    ],
];

const SCENES: [Scene; 5] = [
    Scene {
        name: "containers",
        columns: 120,
        rows: CONTAINERS,
        right: &[],
    },
    Scene {
        name: "pods",
        columns: 110,
        rows: PODS,
        right: &[],
    },
    Scene {
        name: "disk",
        columns: 90,
        rows: DISK,
        right: &[2, 3, 4, 5],
    },
    Scene {
        name: "processes",
        columns: 110,
        rows: PROCESSES,
        right: &[1, 2, 3, 4, 5, 9],
    },
    Scene {
        name: "pods-narrow",
        columns: 64,
        rows: PODS,
        right: &[],
    },
];

/// The shipped font slots, so bold headers really render bold.
fn production_canvas(scale: f32) -> RasterCanvas {
    let fonts = crate::visual_quality::fonts();
    let mut text = Text::new(&fonts);
    text.init_cpu();
    text.set_scale_factor(scale);
    RasterCanvas {
        text,
        rects: Vec::new(),
        scale,
    }
}

fn pack(color: [f32; 4]) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    channel(color[0]) << 16 | channel(color[1]) << 8 | channel(color[2])
}

/// Composite the recorded rectangles with alpha, then the glyphs, onto the
/// backdrop. Coverage is by pixel centre like the lightweight oracle; unlike it,
/// translucent colors blend the way the production renderer does.
fn composite(canvas: &mut RasterCanvas, size: [u32; 2], backdrop: [f32; 4]) -> Vec<u32> {
    let [width, height] = size;
    let scale = canvas.scale;
    let mut pixels = vec![pack(backdrop); (width * height) as usize];
    for ([left, top, w, h], color) in &canvas.rects {
        let alpha = color[3].clamp(0.0, 1.0);
        let x0 = ((left * scale - 0.5).ceil().max(0.0)) as u32;
        let y0 = ((top * scale - 0.5).ceil().max(0.0)) as u32;
        let x1 = (((left + w) * scale - 0.5).ceil().max(0.0) as u32).min(width);
        let y1 = (((top + h) * scale - 0.5).ceil().max(0.0) as u32).min(height);
        for y in y0..y1 {
            for x in x0..x1 {
                let index = (y * width + x) as usize;
                let below = pixels[index];
                let mix = |shift: u32, value: f32| {
                    let old = ((below >> shift) & 255) as f32 / 255.0;
                    ((value * alpha + old * (1.0 - alpha)) * 255.0).round() as u32
                };
                pixels[index] =
                    mix(16, color[0]) << 16 | mix(8, color[1]) << 8 | mix(0, color[2]);
            }
        }
    }
    canvas.text.render_cpu_base(&mut pixels, width, height);
    canvas.text.render_cpu_modal(&mut pixels, width, height);
    pixels
}

struct Frame {
    pixels: Vec<u32>,
    size: [u32; 2],
    /// Every rectangle the paint emitted, in logical pixels, in paint order.
    rects: Vec<([f32; 4], [f32; 4])>,
    /// Every glyph: physical position and color.
    glyphs: Vec<([f32; 2], [u8; 4])>,
    /// Per row and cell: first line's text start and end x, in logical pixels.
    cells: Vec<Vec<[f32; 2]>>,
    /// Per row: top and bottom y, in logical pixels.
    bands: Vec<[f32; 2]>,
    /// Lowest painted edge, in logical pixels.
    bottom: f32,
}

struct Options {
    tables: TableAppearance,
    scale: f32,
    /// Status highlighting is part of the shipped look; tests of pure value
    /// colors switch it off so a tinted row cannot mask what they measure.
    highlight: bool,
    selection: Option<SelectionRange>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tables: TableAppearance::default(),
            scale: 1.0,
            highlight: true,
            selection: None,
        }
    }
}

fn render_scene(scene: &Scene, colors: Colors, options: Options) -> Frame {
    let Options {
        tables,
        scale,
        highlight,
        selection,
    } = options;
    let table = tabulate(scene);
    let lines = table.lines().count();
    let rows = lines * 4 + 6;
    let text = format!("{}\r\n\r\nprompt ", table.replace('\n', "\r\n"));
    // Created at the pane width: output wraps where a real shell would wrap it.
    let mut terminal = Crosswords::new(
        CrosswordsSize::new(scene.columns, rows),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        2000,
    );
    Processor::default().advance(&mut terminal, text.as_bytes());
    let mut content = content(&mut terminal);
    content.selection_range = selection;
    assert_eq!(
        content.inline_tables.surfaces.len(),
        1,
        "{} must be recognised as one table",
        scene.name
    );
    let list = List::from(&colors);
    let mut canvas = production_canvas(scale);
    draw(
        &mut canvas,
        &content,
        [MARGIN, MARGIN, CELL_WIDTH, CELL_HEIGHT],
        FONT,
        scale,
        PaintOptions {
            colors,
            tables,
            highlight: highlight.then(HighlightAppearance::default),
            kubernetes_highlight: highlight.then(HighlightAppearance::default),
            ..Default::default()
        },
        |style| {
            let resolve = |color: &AnsiColor| match color {
                AnsiColor::Named(named) => list[*named],
                AnsiColor::Indexed(index) => list[usize::from(*index)],
                AnsiColor::Spec(rgb) => rgb.to_arr(),
            };
            let (fg, bg) = (resolve(&style.fg), resolve(&style.bg));
            if style.flags.contains(StyleFlags::INVERSE) {
                (bg, fg)
            } else {
                (fg, bg)
            }
        },
    );
    let bottom = canvas
        .rects
        .iter()
        .map(|([_, top, _, height], _)| top + height)
        .fold(0.0_f32, f32::max);
    let size = [
        ((scene.columns as f32 * CELL_WIDTH + MARGIN * 2.0) * scale).ceil() as u32,
        (((bottom + MARGIN).min(rows as f32 * CELL_HEIGHT + MARGIN * 2.0)) * scale).ceil()
            as u32,
    ];
    let glyphs = canvas
        .text
        .instances()
        .iter()
        .map(|glyph| (glyph.pos, glyph.color))
        .collect();
    let surface = &content.inline_tables.surfaces[0];
    let mut cells = Vec::new();
    let mut bands = Vec::new();
    for (index, row) in surface.layout.rows.iter().enumerate() {
        let (first, height) = content
            .inline_tables
            .row_geometry(0, index, &content.command_rows)
            .unwrap();
        let top = MARGIN + first as f32 * CELL_HEIGHT;
        bands.push([top, top + height as f32 * CELL_HEIGHT]);
        cells.push(
            row.cells
                .iter()
                .zip(&surface.layout.columns)
                .map(|(cell, column)| {
                    let left = MARGIN
                        + (column.content_x + cell.leading_cells) as f32 * CELL_WIDTH;
                    let width = cell.fragments.first().map_or(0, |fragment| {
                        fragment.source_cells.end - fragment.source_cells.start
                    });
                    [left, left + width as f32 * CELL_WIDTH]
                })
                .collect(),
        );
    }
    let rects = canvas.rects.clone();
    let pixels = composite(&mut canvas, size, colors.background.0);
    Frame {
        pixels,
        size,
        rects,
        glyphs,
        cells,
        bands,
        bottom,
    }
}

fn write_png(directory: &std::path::Path, name: &str, frame: &Frame) {
    let [width, height] = frame.size;
    image_rs::RgbImage::from_fn(width, height, |x, y| {
        let pixel = frame.pixels[(y * width + x) as usize];
        image_rs::Rgb([(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
    })
    .save(directory.join(format!("{name}.png")))
    .unwrap();
}

fn builtin_themes() -> Vec<(String, Colors)> {
    theme_gallery::builtins()
        .into_iter()
        .map(|entry| {
            (
                entry.name.to_ascii_lowercase().replace(' ', "-"),
                entry.theme.unwrap().colors,
            )
        })
        .collect()
}

fn scene(name: &str) -> &'static Scene {
    SCENES.iter().find(|scene| scene.name == name).unwrap()
}

fn same(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.002)
}

/// Number of glyph pixels in the header text: pixels of the header band, between
/// its first and last word, that differ from the band's own fill.
fn header_ink(frame: &Frame) -> usize {
    let [width, _] = frame.size;
    let at = |x: u32, y: u32| frame.pixels[(y * width + x) as usize];
    let [top, bottom] = frame.bands[0];
    let (first, last) = (
        frame.cells[0].first().unwrap()[0],
        frame.cells[0].last().unwrap()[1],
    );
    let (top, bottom) = (top.ceil() as u32 + 1, bottom.floor() as u32 - 2);
    let ground = at(first as u32 - 2, (top + bottom) / 2);
    (top..bottom)
        .flat_map(|y| (first as u32..last as u32).map(move |x| (x, y)))
        .filter(|&(x, y)| at(x, y) != ground)
        .count()
}

#[test]
fn every_builtin_theme_renders_every_scene_at_every_scale_and_can_write_review_frames() {
    let output =
        std::env::var_os("AUTOMEXIA_TABLE_PREVIEW_DIR").map(std::path::PathBuf::from);
    let themes = builtin_themes();
    assert!(themes.len() >= 2);
    for (slug, colors) in &themes {
        for scene in &SCENES {
            for scale in [1.0, 1.25, 2.0] {
                let frame = render_scene(
                    scene,
                    *colors,
                    Options {
                        scale,
                        ..Options::default()
                    },
                );
                assert!(frame.bottom > MARGIN + CELL_HEIGHT, "{slug} {}", scene.name);
                assert!(!frame.glyphs.is_empty());
                // Nothing may leave the pane, whatever the width or the scale.
                let right = MARGIN + scene.columns as f32 * CELL_WIDTH;
                for ([x, _, w, _], _) in &frame.rects {
                    assert!(
                        *x >= MARGIN - 0.01 && x + w <= right + 0.01,
                        "{slug} {}",
                        scene.name
                    );
                }
                for ([x, _], _) in &frame.glyphs {
                    assert!(
                        *x / scale >= MARGIN - 1.0 && *x / scale <= right + 1.0,
                        "{slug} {} glyph at {x}",
                        scene.name
                    );
                }
                let reviewed = matches!(slug.as_str(), "aurora-night" | "arctic-day");
                if let Some(directory) = output.as_ref().filter(|_| reviewed) {
                    if scale == 1.0 {
                        write_png(directory, &format!("{}-{slug}", scene.name), &frame);
                    }
                    if scale == 2.0 && scene.name == "pods" {
                        write_png(
                            directory,
                            &format!("{}-{slug}@2x", scene.name),
                            &frame,
                        );
                    }
                }
            }
        }
        // A selection across several cells and rows, for the review frames.
        if let Some(directory) = output
            .as_ref()
            .filter(|_| matches!(slug.as_str(), "aurora-night" | "arctic-day"))
        {
            let frame = render_scene(
                scene("pods"),
                *colors,
                Options {
                    highlight: false,
                    selection: Some(SelectionRange::new(
                        Pos::new(Line(1), Column(5)),
                        Pos::new(Line(3), Column(40)),
                        false,
                    )),
                    ..Options::default()
                },
            );
            write_png(directory, &format!("pods-{slug}-selection"), &frame);
        }
    }
}

#[test]
fn default_look_has_a_header_band_a_clear_rule_stripes_and_no_column_rules() {
    for (slug, colors) in builtin_themes() {
        for scale in [1.0, 1.25, 2.0] {
            let frame = render_scene(
                scene("pods"),
                colors,
                Options {
                    scale,
                    ..Options::default()
                },
            );
            let style = TableStyle::new(TableAppearance::default(), colors);
            let stroke = 1.0 / scale;
            let (top, bottom) = (frame.bands[0][0], frame.bands.last().unwrap()[1]);
            // Only the two frame edges are vertical; no rule between columns.
            let vertical: Vec<_> = frame
                .rects
                .iter()
                .filter(|(r, _)| (r[2] - stroke).abs() < 0.001 && r[3] > CELL_HEIGHT)
                .collect();
            assert_eq!(vertical.len(), 2, "{slug} @{scale}: {vertical:?}");
            assert!(vertical
                .iter()
                .all(|(_, color)| same(*color, style.rule_color(Rule::Frame))));
            // Rules across the table: top and bottom frame plus the header rule.
            let horizontal: Vec<_> = frame
                .rects
                .iter()
                .filter(|(r, _)| (r[3] - stroke).abs() < 0.001 && r[2] > 100.0)
                .collect();
            let count = |rule| {
                horizontal
                    .iter()
                    .filter(|(_, color)| same(*color, style.rule_color(rule)))
                    .count()
            };
            assert_eq!(count(Rule::Header), 1, "{slug} @{scale}");
            assert_eq!(count(Rule::Frame), 2, "{slug} @{scale}");
            assert_eq!(
                count(Rule::Hairline),
                0,
                "{slug} @{scale}: stripes separate rows"
            );
            let header_rule = horizontal
                .iter()
                .find(|(_, color)| same(*color, style.rule_color(Rule::Header)))
                .unwrap();
            assert!(
                (header_rule.0[1] + stroke - frame.bands[0][1]).abs() < 0.01 + stroke
            );
            assert!(top < bottom);
            // Row 2 (data row 1) is striped; row 1 is the plain body.
            let striped = style.background(false, 1, 0);
            let wide = |row: usize, color: [f32; 4]| {
                frame.rects.iter().any(|(r, c)| {
                    same(*c, color)
                        && r[2] > 100.0
                        && (r[1] - frame.bands[row][0]).abs() < 0.01
                })
            };
            assert!(
                wide(2, striped),
                "{slug} @{scale}: data row 1 must be striped"
            );
            assert!(!wide(1, striped), "{slug} @{scale}: data row 0 stays plain");
            assert!(
                wide(0, style.background(true, 0, 0)),
                "{slug} @{scale}: header band"
            );
        }
    }
}

#[test]
fn turning_stripes_off_brings_row_hairlines_back_and_explicit_choices_win() {
    let colors = builtin_themes()[0].1;
    let style = TableStyle::new(TableAppearance::default(), colors);
    let stroke = 1.0;
    let hairlines = |tables: TableAppearance| {
        render_scene(
            scene("pods"),
            colors,
            Options {
                tables,
                ..Options::default()
            },
        )
        .rects
        .iter()
        .filter(|(r, c)| {
            (r[3] - stroke).abs() < 0.001
                && r[2] > 100.0
                && same(*c, style.rule_color(Rule::Hairline))
        })
        .count()
    };
    use rio_backend::config::presentation::TableBanding;
    let plain = TableAppearance {
        banding: Some(TableBanding::None),
        ..Default::default()
    };
    // Eight data rows: seven hairlines between them.
    assert_eq!(hairlines(plain), 7);
    assert_eq!(
        hairlines(TableAppearance {
            row_lines: Some(false),
            ..plain
        }),
        0
    );
    assert_eq!(
        hairlines(TableAppearance {
            row_lines: Some(true),
            ..Default::default()
        }),
        7
    );
}

#[test]
fn bold_headers_change_only_the_header_not_the_body_that_follows() {
    let colors = builtin_themes()[0].1;
    let render = |bold: bool| {
        render_scene(
            scene("processes"),
            colors,
            Options {
                tables: TableAppearance {
                    header_bold: Some(bold),
                    ..Default::default()
                },
                highlight: false,
                ..Options::default()
            },
        )
    };
    let (plain, bold) = (render(false), render(true));
    assert_eq!(plain.size, bold.size);
    let split = bold.bands[0][1].ceil() as u32;
    let height = bold.size[1];
    // The header carries more ink when bold ...
    assert!(header_ink(&bold) > header_ink(&plain));
    // ... and the body below it is pixel for pixel the same: a bold glyph must
    // never leak its weight into regular text rasterized afterwards.
    let width = bold.size[0] as usize;
    let body = |frame: &Frame| {
        frame.pixels[split as usize * width..height as usize * width].to_vec()
    };
    assert_eq!(body(&bold), body(&plain));
}

#[test]
fn every_header_looks_alike_whatever_its_words_classify_as() {
    for (slug, colors) in builtin_themes() {
        for name in ["pods", "disk", "containers"] {
            let render = |highlight| {
                render_scene(
                    scene(name),
                    colors,
                    Options {
                        highlight,
                        ..Options::default()
                    },
                )
            };
            let (tinted, plain) = (render(true), render(false));
            let limit = tinted.bands[0][1];
            let header = |frame: &Frame| -> Vec<[u8; 4]> {
                frame
                    .glyphs
                    .iter()
                    .filter(|([_, y], _)| *y < limit)
                    .map(|(_, color)| *color)
                    .collect()
            };
            assert!(!header(&plain).is_empty());
            assert_eq!(header(&tinted), header(&plain), "{slug} {name}");
            assert!(
                tinted.rects.iter().any(|(r, c)| {
                    same(
                        *c,
                        TableStyle::new(TableAppearance::default(), colors)
                            .background(true, 0, 0),
                    ) && (r[1] - tinted.bands[0][0]).abs() < 0.01
                }),
                "{slug} {name}: header keeps its own band"
            );
        }
    }
}

#[test]
fn value_colors_stay_readable_on_the_body_stripe_and_header_in_every_theme() {
    for (slug, colors) in builtin_themes() {
        let style = TableStyle::new(TableAppearance::default(), colors);
        let bands = [
            style.background(false, 0, 0),
            style.background(false, 1, 0),
            style.background(true, 0, 0),
        ];
        for scene in &SCENES {
            let frame = render_scene(
                scene,
                colors,
                Options {
                    highlight: false,
                    ..Options::default()
                },
            );
            for (_, color) in &frame.glyphs {
                let ink = color.map(|channel| f32::from(channel) / 255.0);
                let worst = bands
                    .iter()
                    .map(|band| contrast_ratio(ink, *band))
                    .fold(f32::INFINITY, f32::min);
                assert!(
                    worst >= 4.5,
                    "{slug} {}: {color:?} reads at {worst:.2}",
                    scene.name
                );
            }
        }
    }
}

#[test]
fn paths_are_tinted_as_one_unit_and_plain_text_is_not() {
    for (slug, colors) in builtin_themes() {
        let theme = UiTheme::from_colors(&colors);
        let style = TableStyle::new(TableAppearance::default(), colors);
        let expected: Vec<[u8; 4]> =
            [style.background(false, 0, 0), style.background(false, 1, 0)]
                .into_iter()
                .map(|band| {
                    ui_theme::color_u8(
                        style.inherited_foreground(
                            super::super::inline_tables::RoleColors::new(&theme)
                                .color(CellRole::Path)
                                .unwrap(),
                            band,
                        ),
                    )
                })
                .collect();
        let frame = render_scene(
            scene("disk"),
            colors,
            Options {
                highlight: false,
                ..Options::default()
            },
        );
        let tinted = frame
            .glyphs
            .iter()
            .filter(|(_, color)| expected.contains(color))
            .count();
        // `/`, `/boot/efi`, `/run/user/1000`, `/srv/data` and
        // `/dev/mapper/data`, `/dev/sda1`, `/dev/sda2` carry path color.
        assert!(tinted >= 40, "{slug}: only {tinted} path glyphs");
        let plain =
            style.inherited_foreground(colors.foreground, style.background(false, 0, 0));
        assert!(!expected.contains(&ui_theme::color_u8(plain)), "{slug}");
    }
}

#[test]
fn a_selection_across_neighbouring_cells_is_one_band_without_gaps() {
    let colors = builtin_themes()[0].1;
    let select = |from: usize, to: usize| {
        render_scene(
            scene("pods"),
            colors,
            Options {
                highlight: false,
                selection: Some(SelectionRange::new(
                    Pos::new(Line(1), Column(from)),
                    Pos::new(Line(1), Column(to)),
                    false,
                )),
                ..Options::default()
            },
        )
    };
    let selected = colors.selection_background;
    let in_row_one = |frame: &Frame| -> Vec<[f32; 4]> {
        frame
            .rects
            .iter()
            .filter(|(r, c)| {
                same(*c, selected)
                    && r[1] >= frame.bands[1][0]
                    && r[1] + r[3] <= frame.bands[1][1]
            })
            .map(|(r, _)| *r)
            .collect()
    };
    // The end of "default" through the start of "api-...": the gutter between
    // the two cells is selected too.
    let frame = select(5, 16);
    let (end, start) = (frame.cells[1][0][1], frame.cells[1][1][0]);
    assert!(
        start > end + CELL_WIDTH,
        "a real gutter lies between the cells"
    );
    assert!(
        in_row_one(&frame)
            .iter()
            .any(|r| (r[0] - end).abs() < 0.01 && (r[0] + r[2] - start).abs() < 0.01),
        "{:?}",
        in_row_one(&frame)
    );
    // A selection that stops inside the first cell never leaks into the gutter.
    let frame = select(3, 6);
    let end = frame.cells[1][0][1];
    assert!(in_row_one(&frame).iter().all(|r| r[0] + r[2] <= end + 0.01));
    // A selection that starts in the second cell does not reach back.
    let frame = select(16, 24);
    let start = frame.cells[1][1][0];
    assert!(in_row_one(&frame).iter().all(|r| r[0] >= start - 0.01));
}

#[test]
fn bold_text_does_not_change_later_regular_text() {
    use rio_backend::sugarloaf::text::{TextCellAnchor, TextCellLayout};
    let draw_word = |text: &mut Text, word: &str, bold: bool| {
        let anchors: Vec<_> = word
            .char_indices()
            .enumerate()
            .map(|(column, (byte_offset, _))| TextCellAnchor {
                byte_offset,
                column,
            })
            .collect();
        text.draw_cells_clipped(
            0.0,
            0.0,
            word,
            &DrawOpts {
                font_size: FONT,
                bold,
                ..DrawOpts::default()
            },
            TextCellLayout {
                cell_width: CELL_WIDTH,
                anchors: &anchors,
            },
            [0.0, 0.0, 400.0, 60.0],
        );
    };
    let sizes = |text: &Text, from: usize| -> Vec<[u32; 2]> {
        text.instances()[from..]
            .iter()
            .map(|glyph| glyph.glyph_size)
            .collect()
    };
    let make = || {
        let fonts = crate::visual_quality::fonts();
        let mut text = Text::new(&fonts);
        text.init_cpu();
        text.set_scale_factor(1.0);
        text
    };
    let mut alone = make();
    draw_word(&mut alone, "default", false);
    let regular = sizes(&alone, 0);
    let mut after_bold = make();
    draw_word(&mut after_bold, "NAMESPACE", true);
    let before = after_bold.instances().len();
    draw_word(&mut after_bold, "default", false);
    // Variable-font weight is a property of one glyph run, never of the scaler
    // that rasterized the previous one.
    assert_eq!(sizes(&after_bold, before), regular);
}
