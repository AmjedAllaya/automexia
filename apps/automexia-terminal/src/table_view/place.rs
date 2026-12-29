//! Where table mode puts each row of a captured table on the pane's own cell
//! grid. Pure geometry: no graphics, no terminal state and no input.

use crate::automexia::table_output::cell_width;
use crate::automexia::ui::command_info::RowProjection;
use automexia_ui_model::tables::{
    Explorer, LayoutOptions, Table, TableRowKind, WrappedTable,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn hit(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// The active pane's terminal cells, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Geometry {
    /// Top left of the first terminal cell.
    pub origin: [f32; 2],
    /// Size of one terminal cell.
    pub cell: [f32; 2],
    /// Terminal baseline measured from the bottom of a cell, when known.
    pub baseline: Option<f32>,
    pub font: f32,
    pub columns: usize,
    pub rows: usize,
}

impl Geometry {
    /// Non-finite or negative input becomes an empty pane, never a panic.
    pub fn sanitized(mut self) -> Self {
        let finite = |value: f32, floor: f32| {
            if value.is_finite() {
                value.max(floor)
            } else {
                floor
            }
        };
        self.origin = [finite(self.origin[0], 0.0), finite(self.origin[1], 0.0)];
        self.cell = [finite(self.cell[0], 1.0), finite(self.cell[1], 1.0)];
        self.font = finite(self.font, 1.0);
        self.baseline = self
            .baseline
            .filter(|b| b.is_finite() && *b >= 0.0 && *b <= self.cell[1]);
        self
    }

    /// The pane's cell grid as a rectangle.
    pub fn pane(&self) -> Rect {
        Rect {
            x: self.origin[0],
            y: self.origin[1],
            w: self.columns as f32 * self.cell[0],
            h: self.rows as f32 * self.cell[1],
        }
    }

    /// The rectangle of `height` pane rows starting at `row`.
    pub fn band(&self, row: usize, height: usize) -> Rect {
        Rect {
            x: self.origin[0],
            y: self.origin[1] + row as f32 * self.cell[1],
            w: self.columns as f32 * self.cell[0],
            h: height as f32 * self.cell[1],
        }
    }

    /// A span of cells on one or more pane rows.
    pub fn cells(&self, column: usize, width: usize, row: usize, height: usize) -> Rect {
        Rect {
            x: self.origin[0] + column as f32 * self.cell[0],
            w: width as f32 * self.cell[0],
            ..self.band(row, height)
        }
    }

    /// The pane cell under a point, if the point is over the pane.
    pub fn cell_at(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        if !self.pane().hit(x, y) {
            return None;
        }
        Some((
            ((x - self.origin[0]) / self.cell[0]) as usize,
            ((y - self.origin[1]) / self.cell[1]) as usize,
        ))
    }

    /// Rows the table may use: the last pane row holds the mode bar.
    pub fn table_area(&self) -> usize {
        self.rows.saturating_sub(1)
    }
}

/// Where the grid rows of the captured tables were on screen when table mode
/// opened, so a table is drawn where the eye already is.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScreenRows {
    /// Rows scrolled back from the live bottom.
    pub display_offset: i32,
    /// Terminal rows on screen.
    pub lines: usize,
    pub projection: RowProjection,
}

impl ScreenRows {
    /// The pane row where a table starting on `grid_row` is shown. A table
    /// that starts above the screen is anchored at the top; one below it, or
    /// with nothing on screen, has no anchor.
    pub fn anchor(&self, grid_row: i32) -> Option<usize> {
        let viewport = grid_row.saturating_add(self.display_offset);
        if viewport < 0 {
            return Some(0);
        }
        if viewport as usize >= self.lines {
            return None;
        }
        let visual = self.projection.visual_row(viewport as usize);
        Some(visual.clamp(0, self.lines.saturating_sub(1) as isize) as usize)
    }

    /// Where a table over `rows` of the grid is on screen.
    pub fn spot(&self, rows: &std::ops::RangeInclusive<i32>) -> Spot {
        let anchor = self.anchor(*rows.start());
        Spot {
            anchor,
            end: anchor.map_or(0, |_| self.end(*rows.end())),
        }
    }

    /// The pane row after the one where `grid_row` is shown, or zero when it is
    /// above the screen.
    pub fn end(&self, grid_row: i32) -> usize {
        let viewport = grid_row.saturating_add(self.display_offset);
        if viewport < 0 {
            return 0;
        }
        let next = (viewport as usize).saturating_add(1).min(self.lines);
        self.projection
            .visual_row(next)
            .clamp(0, self.lines as isize) as usize
    }
}

/// Where the captured rows were on screen: the pane row the table starts on,
/// when it is visible, and the row after the last one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spot {
    pub anchor: Option<usize>,
    pub end: usize,
}

/// How the table is shaped for this pane.
#[derive(Default)]
pub(crate) struct Shape {
    /// The layout inline tables would use. `None` draws the rows as printed,
    /// panned horizontally: there is no header, or the pane is too narrow.
    pub laid: Option<WrappedTable>,
    /// Pane rows the whole table takes in printed order.
    pub full_height: usize,
}

impl Shape {
    pub fn new(
        table: &Table,
        explorer: &Explorer,
        columns: usize,
        options: LayoutOptions,
    ) -> Self {
        let laid = explorer
            .header_row()
            .and_then(|_| table.layout(columns, options, cell_width).ok())
            .filter(|laid| laid.width <= columns);
        let mut shape = Self {
            laid,
            full_height: 0,
        };
        // The whole table, not the shown rows: a filter must not shrink the
        // band that hides where the table was.
        let data = (0..table.source().len())
            .filter(|row| table.row_kind(*row) == Some(TableRowKind::Data));
        let height = explorer
            .header_row()
            .into_iter()
            .chain(data)
            .fold(0usize, |total, row| total.saturating_add(shape.height(row)));
        shape.full_height = height;
        shape
    }

    /// Pane rows one source row takes.
    pub fn height(&self, row: usize) -> usize {
        self.laid
            .as_ref()
            .and_then(|laid| laid.rows.get(row))
            .map_or(1, |row| row.height.max(1))
    }

    /// Cells the table is wide.
    pub fn width(&self, table: &Table) -> usize {
        self.laid.as_ref().map_or(table.width(), |laid| laid.width)
    }

    /// The first cell and width of a column, before horizontal panning.
    pub fn column(&self, table: &Table, column: usize) -> Option<(usize, usize)> {
        if let Some(laid) = &self.laid {
            return laid.columns.get(column).map(|c| (c.x, c.width));
        }
        let start = *table.column_starts().get(column)?;
        let end = table
            .column_starts()
            .get(column + 1)
            .copied()
            .unwrap_or(table.width());
        Some((start, end.saturating_sub(start)))
    }

    /// The column holding a cell of the table, before horizontal panning.
    pub fn column_at(&self, table: &Table, cell: usize) -> Option<usize> {
        let count = self
            .laid
            .as_ref()
            .map_or(table.column_starts().len(), |laid| laid.columns.len());
        (0..count).rev().find(|column| {
            self.column(table, *column)
                .is_some_and(|(start, _)| start <= cell)
        })
    }
}

/// One source row on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    /// Row of the captured table.
    pub row: usize,
    /// Position among the shown data rows; `None` for the header.
    pub position: Option<usize>,
    /// First pane row.
    pub y: usize,
    /// Pane rows drawn, clipped to the table area.
    pub height: usize,
}

/// The rows on screen and the band of the pane the table covers.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Placement {
    pub top: usize,
    /// Pane row after the covered band. The band always covers where the whole
    /// table was, so a filtered view never leaves old rows showing through.
    pub band_end: usize,
    /// Pane rows available to data rows.
    pub data_rows: usize,
    pub lines: Vec<Placed>,
}

fn header_height(shape: &Shape, explorer: &Explorer) -> usize {
    explorer.header_row().map_or(0, |row| shape.height(row))
}

/// The pane row the table starts on: its anchor, moved up as far as needed to
/// show as much of the table as fits. Without an anchor it ends at the bottom,
/// like the latest output.
fn top_row(shape: &Shape, geometry: &Geometry, spot: Spot) -> usize {
    let room = geometry.table_area().saturating_sub(shape.full_height);
    spot.anchor.map_or(room, |anchor| anchor.min(room))
}

/// Data rows the table area holds below the header.
pub(crate) fn data_rows(
    shape: &Shape,
    explorer: &Explorer,
    geometry: &Geometry,
    spot: Spot,
) -> usize {
    geometry
        .table_area()
        .saturating_sub(top_row(shape, geometry, spot))
        .saturating_sub(header_height(shape, explorer))
}

/// The largest first position that still fills the data rows.
pub(crate) fn last_first(shape: &Shape, explorer: &Explorer, data_rows: usize) -> usize {
    let shown = explorer.shown();
    lowest_first(shape, shown, shown.len().saturating_sub(1), data_rows)
}

/// The smallest first position that still shows the row at `position` whole.
fn lowest_first(
    shape: &Shape,
    shown: &[usize],
    position: usize,
    data_rows: usize,
) -> usize {
    let height = |at: usize| shown.get(at).map_or(1, |row| shape.height(*row));
    let mut first = position;
    let mut used = height(position);
    while first > 0 && used.saturating_add(height(first - 1)) <= data_rows {
        first -= 1;
        used += height(first);
    }
    first
}

/// The first shown position after scrolling just far enough to show the cursor.
pub(crate) fn follow(
    shape: &Shape,
    explorer: &Explorer,
    data_rows: usize,
    first: usize,
) -> usize {
    let cursor = explorer.cursor();
    let lowest = lowest_first(shape, explorer.shown(), cursor, data_rows);
    first
        .min(cursor)
        .max(lowest)
        .min(last_first(shape, explorer, data_rows))
}

pub(crate) fn place(
    shape: &Shape,
    explorer: &Explorer,
    geometry: &Geometry,
    spot: Spot,
    first: usize,
) -> Placement {
    let area = geometry.table_area();
    let top = top_row(shape, geometry, spot);
    let mut lines = Vec::new();
    let mut y = top;
    if let Some(row) = explorer.header_row().filter(|_| y < area) {
        let height = shape.height(row).min(area - y);
        lines.push(Placed {
            row,
            position: None,
            y,
            height,
        });
        y += height;
    }
    for (position, row) in explorer.shown().iter().enumerate().skip(first) {
        if y >= area {
            break;
        }
        let height = shape.height(*row).min(area - y);
        lines.push(Placed {
            row: *row,
            position: Some(position),
            y,
            height,
        });
        y += height;
    }
    Placement {
        top,
        band_end: y
            .max(top.saturating_add(shape.full_height))
            .max(spot.end)
            .min(area),
        data_rows: data_rows(shape, explorer, geometry, spot),
        lines,
    }
}

/// A list of `items` next to the cursor cell: below it when there is room,
/// else above, else against the bottom of the table area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Popup {
    pub column: usize,
    pub row: usize,
    pub width: usize,
    pub height: usize,
    /// First item drawn; the list scrolls to keep the selection visible.
    pub first: usize,
}

impl Popup {
    /// The item on a pane cell.
    pub fn item_at(&self, column: usize, row: usize) -> Option<usize> {
        ((self.column..self.column + self.width).contains(&column)
            && (self.row..self.row + self.height).contains(&row))
        .then(|| self.first + row - self.row)
    }
}

pub(crate) fn popup(
    geometry: &Geometry,
    items: usize,
    width: usize,
    selected: usize,
    cell: Rect,
) -> Popup {
    let area = geometry.table_area();
    let width = width.min(geometry.columns);
    let height = items.min(area);
    // `cell` is in pane cells: column, row, width and height.
    let (column, row, below) =
        (cell.x as usize, cell.y as usize, (cell.y + cell.h) as usize);
    let row = if below.saturating_add(height) <= area {
        below
    } else if row >= height {
        row - height
    } else {
        area - height
    };
    Popup {
        column: column.min(geometry.columns - width),
        row,
        width,
        height,
        first: (selected + 1).saturating_sub(height).min(items - height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: usize) -> Table {
        Table::detect(
            std::iter::once("NAME     STATUS     AGE".to_owned())
                .chain((0..rows).map(|row| format!("pod-{row:02}   Running    {row}d")))
                .collect(),
            cell_width,
        )
        .unwrap()
    }

    fn geometry(columns: usize, rows: usize) -> Geometry {
        Geometry {
            origin: [10.0, 20.0],
            cell: [8.0, 16.0],
            font: 14.0,
            columns,
            rows,
            ..Geometry::default()
        }
    }

    fn spot(anchor: Option<usize>) -> Spot {
        Spot { anchor, end: 0 }
    }

    fn shape(table: &Table, explorer: &Explorer, columns: usize) -> Shape {
        Shape::new(table, explorer, columns, LayoutOptions::default())
    }

    #[test]
    fn the_table_stays_where_it_was_unless_it_would_not_fit() {
        let table = table(3);
        let explorer = Explorer::new(&table).unwrap();
        let shape = shape(&table, &explorer, 80);
        assert_eq!(shape.full_height, 4);
        // It fits below its anchor, so it does not move.
        let placed = place(&shape, &explorer, &geometry(80, 24), spot(Some(5)), 0);
        assert_eq!((placed.top, placed.band_end), (5, 9));
        assert_eq!(
            placed.lines.iter().map(|line| line.y).collect::<Vec<_>>(),
            [5, 6, 7, 8]
        );
        // Too close to the bar: it moves up just enough to be whole.
        let placed = place(&shape, &explorer, &geometry(80, 24), spot(Some(22)), 0);
        assert_eq!((placed.top, placed.band_end), (19, 23));
        // Unknown position: it ends at the bottom, like the latest output.
        let placed = place(&shape, &explorer, &geometry(80, 24), spot(None), 0);
        assert_eq!(placed.top, 19);
    }

    #[test]
    fn a_long_table_fills_the_pane_and_scrolls_under_its_header() {
        let table = table(60);
        let mut explorer = Explorer::new(&table).unwrap();
        let shape = shape(&table, &explorer, 80);
        let geometry = geometry(80, 10);
        let data = data_rows(&shape, &explorer, &geometry, spot(Some(4)));
        assert_eq!(data, 8);
        explorer.move_to(usize::MAX);
        let first = follow(&shape, &explorer, data, 0);
        assert_eq!(first, 52);
        let placed = place(&shape, &explorer, &geometry, spot(Some(4)), first);
        assert_eq!((placed.top, placed.band_end), (0, 9));
        assert_eq!(placed.lines[0].position, None);
        assert_eq!(placed.lines.last().unwrap().position, Some(59));
        // Moving back up scrolls only when the cursor leaves the view.
        explorer.move_to(55);
        assert_eq!(follow(&shape, &explorer, data, first), 52);
        explorer.move_to(50);
        assert_eq!(follow(&shape, &explorer, data, first), 50);
        explorer.move_to(0);
        assert_eq!(follow(&shape, &explorer, data, 50), 0);
    }

    #[test]
    fn a_filtered_view_still_covers_the_whole_table_that_was_there() {
        let table = table(10);
        let mut explorer = Explorer::new(&table).unwrap();
        let shape = shape(&table, &explorer, 80);
        explorer.set_filter(&table, "pod-03");
        let placed = place(&shape, &explorer, &geometry(80, 24), spot(Some(2)), 0);
        assert_eq!(placed.lines.len(), 2);
        assert_eq!((placed.top, placed.band_end), (2, 13));
    }

    #[test]
    fn wrapped_rows_take_the_rows_inline_presentation_gives_them() {
        let table = Table::detect(
            vec![
                "NAME     IMAGE".into(),
                "web      registry.example.test/team/a-very-long-image-name:1.2.3".into(),
                "db       postgres:17".into(),
            ],
            cell_width,
        )
        .unwrap();
        let explorer = Explorer::new(&table).unwrap();
        let shape = shape(&table, &explorer, 40);
        let laid = shape.laid.as_ref().expect("laid out");
        assert_eq!(
            table
                .layout(40, LayoutOptions::default(), cell_width)
                .unwrap(),
            *laid
        );
        assert!(shape.height(1) > 1, "{}", shape.height(1));
        assert_eq!(shape.height(2), 1);
        assert!(shape.width(&table) <= 40);
        // Too narrow to lay out: the printed rows are shown and panned.
        let narrow = super::Shape::new(&table, &explorer, 4, LayoutOptions::default());
        assert!(narrow.laid.is_none());
        assert_eq!(narrow.width(&table), table.width());
    }

    #[test]
    fn cells_and_columns_map_both_ways_and_hostile_geometry_is_empty() {
        let table = table(2);
        let explorer = Explorer::new(&table).unwrap();
        let shape = shape(&table, &explorer, 80);
        for column in 0..3 {
            let (start, width) = shape.column(&table, column).unwrap();
            assert_eq!(shape.column_at(&table, start), Some(column));
            assert_eq!(shape.column_at(&table, start + width - 1), Some(column));
        }
        let geometry = geometry(80, 24);
        assert_eq!(geometry.cell_at(10.0, 20.0), Some((0, 0)));
        assert_eq!(geometry.cell_at(9.0, 20.0), None);
        assert_eq!(geometry.cell_at(10.0 + 8.0 * 80.0, 20.0), None);
        let hostile = Geometry {
            origin: [f32::NAN, f32::INFINITY],
            cell: [0.0, -4.0],
            baseline: Some(f32::NAN),
            font: f32::NAN,
            columns: 0,
            rows: 0,
        }
        .sanitized();
        assert_eq!(hostile.cell_at(0.0, 0.0), None);
        assert_eq!(hostile.table_area(), 0);
        assert!(place(&shape, &explorer, &hostile, spot(Some(3)), 0)
            .lines
            .is_empty());
    }

    #[test]
    fn anchors_follow_the_scroll_position_and_screen_bounds() {
        let mut rows = ScreenRows {
            display_offset: 0,
            lines: 24,
            ..ScreenRows::default()
        };
        assert_eq!(rows.anchor(0), Some(0));
        assert_eq!(rows.anchor(7), Some(7));
        assert_eq!(rows.anchor(-3), Some(0));
        assert_eq!(rows.anchor(24), None);
        rows.display_offset = 10;
        assert_eq!(rows.anchor(-3), Some(7));
        // A taller presentation row above pushes the table down with it.
        rows.display_offset = 0;
        rows.projection.rebuild(24, &[(1, 3)]);
        assert_eq!(rows.anchor(4), Some(6));
    }
}
