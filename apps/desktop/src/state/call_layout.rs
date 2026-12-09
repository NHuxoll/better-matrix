//! Call geometry, independent of Rune and media delivery. The same plan places tiles and
//! decides which videos the desktop watches.

const GAP: f32 = 12.0;
const ASPECT: f32 = 16.0 / 9.0;
const MIN_WIDTH: f32 = 160.0;
const MIN_HEIGHT: f32 = 90.0;
const MAX_TILES: usize = 25;

/// A participant's surface, independent of a camera restarting with another video ID.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CallTile {
    Camera(String),
    Screen(String),
}

impl CallTile {
    pub fn participant(&self) -> &str {
        match self {
            Self::Camera(key) | Self::Screen(key) => key,
        }
    }

    pub fn screen(&self) -> bool {
        matches!(self, Self::Screen(_))
    }
}

/// Focus without a pin follows the speaker; a pin overrides automatic selection locally.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CallLayout {
    #[default]
    Auto,
    Grid,
    Focus(Option<CallTile>),
}

/// A corner of the remote video, where a one-to-one call's self-view floats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl Corner {
    pub fn left(self) -> bool {
        matches!(self, Self::TopLeft | Self::BottomLeft)
    }

    pub fn top(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight)
    }

    /// The corner of `rect` nearest `point`: where a self-view dropped there snaps to.
    pub fn nearest(rect: [f32; 4], point: [f32; 2]) -> Self {
        let [x, y, w, h] = rect;
        match (point[0] < x + w / 2.0, point[1] < y + h / 2.0) {
            (true, true) => Self::TopLeft,
            (false, true) => Self::TopRight,
            (true, false) => Self::BottomLeft,
            (false, false) => Self::BottomRight,
        }
    }
}

/// The smallest and largest self-view, as a share of the remote video's width.
pub const SELF_VIEW_SCALE: std::ops::RangeInclusive<f32> = 0.15..=0.45;
/// Smaller than this along its longer side, the self-view shows too little to be worth it.
const SELF_VIEW_MIN: f32 = 96.0;

/// Where a one-to-one call's self-view floats over the remote video, and how large it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelfView {
    pub corner: Corner,
    /// Its width as a share of the remote video's, within [`SELF_VIEW_SCALE`].
    pub scale: f32,
}

impl Default for SelfView {
    fn default() -> Self {
        Self { corner: Corner::default(), scale: 0.25 }
    }
}

impl SelfView {
    /// A scale the self-view may take.
    pub fn clamp(scale: f32) -> f32 {
        if scale.is_finite() { scale.clamp(*SELF_VIEW_SCALE.start(), *SELF_VIEW_SCALE.end()) } else { 0.25 }
    }

    /// The narrowest and widest the self-view may be over `main` (the remote video) for a
    /// camera of `aspect`: at most 45% of the video's width, half its height, and inside it;
    /// at least a third of that and [`SELF_VIEW_MIN`] along its longer side (unless the video
    /// is too small for even that). The scales span this range, so a camera whose shape the
    /// video's height limits still resizes.
    fn widths(main: [f32; 2], aspect: f32) -> (f32, f32) {
        let [w, h] = main;
        let room = [(w - 2.0 * GAP).max(0.0), (h - 2.0 * GAP).max(0.0)];
        let widest = (w * SELF_VIEW_SCALE.end()).min(h * 0.5 * aspect).min(room[0]).min(room[1] * aspect);
        let ratio = SELF_VIEW_SCALE.start() / SELF_VIEW_SCALE.end();
        let narrowest = (widest * ratio).max(SELF_VIEW_MIN * aspect.min(1.0)).min(widest);
        (narrowest, widest)
    }

    /// Where `scale` falls between the smallest scale (0) and the largest (1).
    fn share(scale: f32) -> f32 {
        let (low, high) = (*SELF_VIEW_SCALE.start(), *SELF_VIEW_SCALE.end());
        (Self::clamp(scale) - low) / (high - low)
    }

    /// The scale that makes the self-view `width` wide over `main` for a camera of `aspect`:
    /// how a resize by the pointer turns into a scale.
    pub fn scale_for(main: [f32; 4], aspect: f32, width: f32) -> f32 {
        let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { ASPECT };
        let (narrowest, widest) = Self::widths([main[2], main[3]], aspect);
        let share = if widest > narrowest { (width - narrowest) / (widest - narrowest) } else { 0.0 };
        let (low, high) = (*SELF_VIEW_SCALE.start(), *SELF_VIEW_SCALE.end());
        Self::clamp(low + share.clamp(0.0, 1.0) * (high - low))
    }

    /// The self-view's rectangle in the corner of `main` (the remote video), for a camera of
    /// `aspect`: never outside it.
    pub fn place(self, main: [f32; 4], aspect: f32) -> [f32; 4] {
        let [x, y, w, h] = main;
        let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { ASPECT };
        let (narrowest, widest) = Self::widths([w, h], aspect);
        let width = narrowest + (widest - narrowest) * Self::share(self.scale);
        let height = width / aspect;
        let left = if self.corner.left() { x + GAP } else { x + w - GAP - width };
        let top = if self.corner.top() { y + GAP } else { y + h - GAP - height };
        // A video smaller than the margins keeps it inside all the same.
        [left.clamp(x, (x + w - width).max(x)), top.clamp(y, (y + h - height).max(y)), width, height]
    }
}

/// The shares of the viewport the user set: the participant strip's and the self-view's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Proportions {
    /// The participant strip's share of the viewport, 0.18 to 0.4.
    pub strip: f32,
    pub self_view: SelfView,
}

impl Default for Proportions {
    fn default() -> Self {
        Self { strip: 0.24, self_view: SelfView::default() }
    }
}

#[derive(Clone, Debug)]
pub struct TileGeometry {
    pub key: CallTile,
    pub aspect: f32,
}

#[derive(Clone, Debug)]
pub struct PlacedTile {
    pub key: CallTile,
    pub rect: [f32; 4],
    pub inset: bool,
}

#[derive(Debug, Default)]
pub struct CallPlan {
    pub tiles: Vec<PlacedTile>,
    pub page: usize,
    pub pages: usize,
    /// The draggable boundary between the main view and the participant strip.
    pub divider: Option<[f32; 4]>,
    pub strip_beside: bool,
}

impl CallPlan {
    pub fn single(key: CallTile, size: [f32; 2], aspect: f32) -> Self {
        Self {
            tiles: vec![PlacedTile { key, rect: fitted([0.0, 0.0, size[0], size[1]], aspect), inset: false }],
            pages: 1,
            ..Default::default()
        }
    }
}

/// The narrowest and widest a tile gets in the grid and the strip: a feed shaped more oddly
/// still shows whole, fitted inside, rather than one feed squeezing everyone else.
pub const TILE_SHAPES: std::ops::RangeInclusive<f32> = 9.0 / 21.0..=21.0 / 9.0;
/// The shape of a voice call's faces.
const FACE_SHAPE: f32 = 1.2;

/// The shape a tile takes in the grid and the strip: its feed's, within [`TILE_SHAPES`]. A tile
/// without video arrives with the default 16:9.
fn tile_shape(aspect: f32) -> f32 {
    if aspect.is_finite() && aspect > 0.0 { aspect.clamp(*TILE_SHAPES.start(), *TILE_SHAPES.end()) } else { ASPECT }
}

/// How tiles of `shapes` at `height` wrap into rows no wider than `width`, kept in order: each
/// row's tile count. A tile wider than `width` takes a row alone.
fn wrap(shapes: &[f32], height: f32, width: f32) -> Vec<usize> {
    let mut rows: Vec<usize> = Vec::new();
    let mut used = 0.0;
    for shape in shapes {
        let tile = shape * height;
        match rows.last_mut() {
            Some(count) if used + GAP + tile <= width => {
                *count += 1;
                used += GAP + tile;
            }
            _ => {
                rows.push(1);
                used = tile;
            }
        }
    }
    rows
}

/// Halves `[low, high]` towards the boundary where `fits` turns false; `fits(low)` holds.
fn bisect(mut low: f32, mut high: f32, fits: impl Fn(f32) -> bool) -> (f32, f32) {
    for _ in 0..32 {
        let middle = (low + high) / 2.0;
        if fits(middle) { low = middle } else { high = middle }
    }
    (low, high)
}

/// A justified grid: rows of tiles at one shared height, each tile its own shape, kept in order.
/// The height is the tallest at which the rows fit `bounds`; the rows are then evened out and
/// each centred, with any incomplete row at the bottom.
fn justified(shapes: &[f32], bounds: [f32; 4]) -> Vec<[f32; 4]> {
    if shapes.is_empty() {
        return Vec::new();
    }
    let [x, y, w, h] = bounds;
    let widest = shapes.iter().copied().fold(0.0, f32::max);
    let (height, _) = bisect(0.0, h.max(0.0), |height| {
        let rows = wrap(shapes, height, w).len() as f32;
        widest * height <= w && rows * height + GAP * (rows - 1.0) <= h
    });
    // The narrowest rows that still need no more of them, so the last isn't left near empty.
    let rows = wrap(shapes, height, w).len();
    let (_, width) = bisect(0.0, w.max(0.0), |width| wrap(shapes, height, width).len() > rows);
    let counts = wrap(shapes, height, width.min(w));
    // The exact height those rows allow, rather than the search's approximation.
    let lines = counts.len() as f32;
    let mut first = 0;
    let mut height = ((h - GAP * (lines - 1.0)) / lines).max(0.0);
    for &count in &counts {
        let total: f32 = shapes[first..first + count].iter().sum();
        height = height.min(((w - GAP * (count - 1) as f32) / total).max(0.0));
        first += count;
    }
    let mut top = y + (h - lines * height - GAP * (lines - 1.0)) / 2.0;
    let mut rects = Vec::with_capacity(shapes.len());
    let mut first = 0;
    for count in counts {
        let row = &shapes[first..first + count];
        let length = row.iter().sum::<f32>() * height + GAP * (count - 1) as f32;
        let mut left = x + (w - length) / 2.0;
        for shape in row {
            rects.push([left, top, shape * height, height]);
            left += shape * height + GAP;
        }
        top += height + GAP;
        first += count;
    }
    rects
}

/// Every tile in a justified grid, on the stage or in the participant strip; a voice call's
/// faces all share one shape. Each page holds as many tiles as stay at least as large as the
/// minimum cell fitted to their shape (one at the very least, never more than [`MAX_TILES`]),
/// so pages differ in size when shapes do; shows page `page`, or the last.
fn gallery(tiles: &[&TileGeometry], bounds: [f32; 4], page: usize, voice: bool) -> CallPlan {
    if tiles.is_empty() {
        return CallPlan::default();
    }
    let (shapes, minimum): (Vec<f32>, _) = if voice {
        (tiles.iter().map(|_| FACE_SHAPE).collect(), [104.0, 80.0])
    } else {
        (tiles.iter().map(|tile| tile_shape(tile.aspect)).collect(), [MIN_WIDTH, MIN_HEIGHT])
    };
    let legible = |shapes: &[f32]| {
        justified(shapes, bounds).iter().zip(shapes).all(|(rect, shape)| {
            let [_, _, width, height] = fitted([0.0, 0.0, minimum[0], minimum[1]], *shape);
            rect[2] >= width && rect[3] >= height
        })
    };
    let mut starts = vec![0];
    let mut start = 0;
    while start < tiles.len() {
        // Fewer tiles never shrink the others, so the most that stay legible bisect.
        let (mut low, mut high) = (1, (tiles.len() - start).min(MAX_TILES));
        while low < high {
            let middle = (low + high).div_ceil(2);
            if legible(&shapes[start..start + middle]) { low = middle } else { high = middle - 1 }
        }
        start += low;
        starts.push(start);
    }
    let pages = starts.len() - 1;
    let page = page.min(pages - 1);
    let shown = starts[page]..starts[page + 1];
    let rects = justified(&shapes[shown.clone()], bounds);
    CallPlan {
        tiles: tiles[shown]
            .iter()
            .zip(rects)
            .map(|(tile, rect)| PlacedTile { key: tile.key.clone(), rect, inset: false })
            .collect(),
        page,
        pages,
        ..Default::default()
    }
}

fn fitted(bounds: [f32; 4], aspect: f32) -> [f32; 4] {
    let [x, y, w, h] = bounds;
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { ASPECT };
    let width = w.min(h * aspect);
    let height = width / aspect;
    [x + (w - width) / 2.0, y + (h - height) / 2.0, width, height]
}

/// All sizes are points in the tile viewport; controls and paging live outside this rectangle.
pub fn plan(
    tiles: &[TileGeometry],
    size: [f32; 2],
    layout: &CallLayout,
    speaker: Option<&str>,
    page: usize,
    proportions: Proportions,
    voice: bool,
) -> CallPlan {
    let [w, h] = size;
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return CallPlan::default();
    }
    let bounds = [0.0, 0.0, w, h];
    let all: Vec<_> = tiles.iter().collect();
    if voice || matches!(layout, CallLayout::Grid) {
        return gallery(&all, bounds, page, voice);
    }
    let screen = tiles.iter().find(|tile| tile.key.screen());
    let remote = tiles.iter().find(|tile| !tile.key.screen() && !tile.key.participant().is_empty());
    let main = match layout {
        CallLayout::Focus(pin) => pin
            .as_ref()
            .and_then(|key| tiles.iter().find(|tile| tile.key == *key))
            .or_else(|| {
                speaker.and_then(|key| tiles.iter().find(|tile| !tile.key.screen() && tile.key.participant() == key))
            })
            .or(remote)
            .or(screen)
            .or_else(|| tiles.first()),
        CallLayout::Auto => screen.or_else(|| {
            let remote_count =
                tiles.iter().filter(|tile| !tile.key.screen() && !tile.key.participant().is_empty()).count();
            (remote_count == 1).then_some(remote).flatten()
        }),
        CallLayout::Grid => None,
    };
    let Some(main) = main else { return gallery(&all, bounds, page, false) };
    let others: Vec<_> = tiles.iter().filter(|tile| tile.key != main.key).collect();
    if others.is_empty() {
        return CallPlan::single(main.key.clone(), size, main.aspect);
    }
    // A one-to-one camera call keeps a small self-view in a corner of the remote video, which
    // the user moves and resizes.
    if !main.key.screen() && others.len() == 1 && others[0].key == CallTile::Camera(String::new()) {
        let main_rect = fitted(bounds, main.aspect);
        return CallPlan {
            tiles: vec![
                PlacedTile { key: main.key.clone(), rect: main_rect, inset: false },
                PlacedTile {
                    key: others[0].key.clone(),
                    rect: proportions.self_view.place(main_rect, others[0].aspect),
                    inset: true,
                },
            ],
            pages: 1,
            ..Default::default()
        };
    }
    let beside = w / h >= 1.5 && w >= 640.0;
    let fraction = proportions.strip.clamp(0.18, 0.4);
    let (main_bounds, strip_bounds, divider) = if beside {
        let width = (w * fraction).max(160.0).min(w * 0.4);
        let edge = w - width - GAP;
        ([0.0, 0.0, edge, h], [w - width, 0.0, width, h], [edge, 0.0, GAP, h])
    } else {
        let height = (h * fraction).max(90.0).min(h * 0.4);
        let edge = (h - height - GAP).max(0.0);
        ([0.0, 0.0, w, edge], [0.0, h - height, w, height], [0.0, edge, w, GAP])
    };
    // The strip is a gallery of its own: below the main view, mostly one row at its height;
    // beside it, portrait feeds pair up rather than each taking the strip's whole width.
    let mut result = gallery(&others, strip_bounds, page, false);
    result.tiles.insert(0, PlacedTile { key: main.key.clone(), rect: fitted(main_bounds, main.aspect), inset: false });
    result.divider = Some(divider);
    result.strip_beside = beside;
    result
}

#[cfg(test)]
mod tests;
