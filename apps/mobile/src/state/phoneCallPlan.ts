// The call plan of a phone's full video stage (ADR 0010). The desktop's planner
// (`state/callLayout`) letterboxes 16:9 tiles into a wide window; a phone held upright is the
// other way round and its people film upright (9:16). So on a phone, as FaceTime, WhatsApp,
// Signal and Google Meet lay out calls: one other person fills the screen with the user's camera
// floating over them in its own shape (the self-view, dragged to a corner); two share the screen
// top and bottom with the self-view floating; more fill a two-column grid that pages, the user
// among them; a shared screen or a focused person takes the top with everyone else in a strip of
// upright cards below. One other person reaches under the floating controls; tiled layouts end
// above them and grow when they hide (Meet). Pure: the stage measures, this places.

import {
  type CallLayout,
  type CallPlan,
  type CallTile,
  camera,
  type PlacedTile,
  type Rect,
  sameTile,
} from './callLayout';

/** The corner of the stage the self-view floats in. */
export type Corner = 'topLeft' | 'topRight' | 'bottomLeft' | 'bottomRight';

export const DEFAULT_CORNER: Corner = 'bottomRight';

/**
 * What the stage keeps clear of, in points from its top and bottom: the floating controls (or
 * the home indicator while they hide). The self-view floats clear of it; tiles stop at it.
 */
export interface Reserve {
  top: number;
  bottom: number;
  /** Whether the paging row shows above the controls (they show) once the stage pages. */
  paging: boolean;
}

/** The paging row's height, over the controls while the stage pages. */
export const PAGER = 40;

/** A surface with its video's shape (width over height), when the shape is known. */
export interface PhoneTile {
  key: CallTile;
  aspect: number | null;
}

/** Around and between tiled surfaces. */
export const PAD = 6;

export const GAP = 6;

/** The self-view's distance from the stage's edges. */
export const MARGIN = 12;

/** A stage whose shorter side is below this is a phone's; tablets keep the desktop's planner. */
const PHONE = 600;

/** A phone's upright camera: what its own and other phones' cameras send while held upright. */
export const UPRIGHT = 9 / 16;

/** Strip cards stand upright on a portrait stage, and lie down beside a landscape one. */
const CARD = 3 / 4;

export function isPhoneStage(size: [number, number]): boolean {
  const shorter = Math.min(size[0], size[1]);

  return shorter > 0 && shorter < PHONE;
}

/** The shape of the user's own camera: measured, else upright as the phone is held. */
export function ownAspect(measured: number | undefined, size: [number, number]): number {
  if (measured !== undefined && Number.isFinite(measured) && measured > 0) return measured;

  return size[0] < size[1] ? UPRIGHT : 1 / UPRIGHT;
}

/** The corner a self-view dropped with its centre at `point` snaps to. */
export function nearestCorner(point: [number, number], size: [number, number]): Corner {
  const top = point[1] < size[1] / 2;
  const left = point[0] < size[0] / 2;

  if (top) return left ? 'topLeft' : 'topRight';

  return left ? 'bottomLeft' : 'bottomRight';
}

/** Whether a tile is the whole stage, edge to edge: it gets no corners and no name. */
export function fillsStage(rect: Rect, size: [number, number]): boolean {
  return rect[0] <= 0 && rect[1] <= 0 && rect[2] >= size[0] && rect[3] >= size[1];
}

/**
 * The self-view over the stage in `corner`, in its camera's shape: its longer side 40% of the
 * stage's shorter side (112–200 points), at most a third of the room the controls leave, and
 * clear of them.
 */
export function selfViewRect(
  size: [number, number],
  aspect: number,
  corner: Corner,
  reserve: Reserve,
): Rect {
  const [w, h] = size;
  const ratio = Number.isFinite(aspect) && aspect > 0 ? aspect : UPRIGHT;
  const top = reserve.top + MARGIN;
  const bottom = h - reserve.bottom - MARGIN;
  const longest = Math.min(Math.max(Math.min(w, h) * 0.4, 112), 200);
  // The longer side fits a third of the free height (and of the width, lying down).
  const room = Math.max(Math.min(bottom - top, h) / 3, 0);
  let width = ratio < 1 ? longest * ratio : longest;
  let height = ratio < 1 ? longest : longest / ratio;
  const shrink = Math.min(1, room / Math.max(height, 1), w / 3 / Math.max(width, 1));
  width *= shrink;
  height *= shrink;
  const left = corner === 'topLeft' || corner === 'bottomLeft';
  const above = corner === 'topLeft' || corner === 'topRight';
  const x = left ? MARGIN : w - MARGIN - width;
  const y = above ? top : bottom - height;

  return [Math.max(x, 0), Math.min(Math.max(y, 0), Math.max(h - height, 0)), width, height];
}

function emptyPlan(): CallPlan {
  return { tiles: [], page: 0, pages: 0, divider: null, stripBeside: false };
}

/** One surface over the whole stage. */
function whole(tile: PhoneTile, size: [number, number]): CallPlan {
  return { ...emptyPlan(), tiles: [placed(tile, [0, 0, size[0], size[1]])], pages: 1 };
}

function placed(tile: PhoneTile, rect: Rect, inset = false): PlacedTile {
  return { key: tile.key, rect, inset };
}

/** `rect` shrunk to `aspect`, centred: a surface in its video's own shape. */
function fitted(rect: Rect, aspect: number): Rect {
  const [x, y, w, h] = rect;
  const width = Math.min(w, h * aspect);
  const height = width / aspect;

  return [x + (w - width) / 2, y + (h - height) / 2, width, height];
}

/**
 * Tiles in rows filling `bounds`: one column (two side by side lying down) for up to two,
 * else two columns of up to three rows (three columns of two lying down), paging past that.
 * A last row with fewer tiles stretches them across.
 */
export function phoneGrid(tiles: readonly PhoneTile[], bounds: Rect, page: number): CallPlan {
  if (tiles.length === 0) return emptyPlan();
  const [x, y, w, h] = bounds;
  const upright = h >= w;
  const few = tiles.length <= 2;
  const columns = few ? (upright ? 1 : tiles.length) : upright ? 2 : 3;
  const rowsPerPage = few ? (upright ? tiles.length : 1) : upright ? 3 : 2;
  const capacity = columns * rowsPerPage;
  const pages = Math.ceil(tiles.length / capacity);
  const shownPage = Math.min(Math.max(page, 0), pages - 1);
  const shown = tiles.slice(shownPage * capacity, (shownPage + 1) * capacity);
  const rows = Math.ceil(shown.length / columns);
  const height = Math.max((h - 2 * PAD - GAP * (rows - 1)) / rows, 0);

  const rects = shown.map((_, i): Rect => {
    const row = Math.floor(i / columns);
    const inRow = Math.min(columns, shown.length - row * columns);
    const width = Math.max((w - 2 * PAD - GAP * (inRow - 1)) / inRow, 0);

    return [x + PAD + (i % columns) * (width + GAP), y + PAD + row * (height + GAP), width, height];
  });

  return {
    ...emptyPlan(),
    tiles: shown.map((tile, i) => placed(tile, rects[i] ?? [x, y, 0, 0])),
    page: shownPage,
    pages,
  };
}

/**
 * A focused surface (a shared screen, a pinned or speaking person) in its own shape when known,
 * with the others in a strip of cards right below it (beside it, lying down), paging; together
 * they sit centred in `bounds`.
 */
export function focusedPlan(
  main: PhoneTile,
  others: readonly PhoneTile[],
  bounds: Rect,
  page: number,
): CallPlan {
  const [x, y, w, h] = bounds;
  const upright = h >= w;
  let mainBounds: Rect;
  let strip: Rect;
  let card: [number, number];

  if (upright) {
    const height = Math.min(Math.max(h * 0.2, 96), 168);
    mainBounds = [x + PAD, y + PAD, w - 2 * PAD, h - 2 * PAD - GAP - height];
    const mainHeight = main.aspect !== null ? fitted(mainBounds, main.aspect)[3] : mainBounds[3];
    // What the main surface leaves over goes above and below the pair of them.
    const spare = Math.max(mainBounds[3] - mainHeight, 0) / 2;
    mainBounds = [mainBounds[0], mainBounds[1] + spare, mainBounds[2], mainHeight];
    strip = [x + PAD, mainBounds[1] + mainHeight + GAP, w - 2 * PAD, height];
    card = [height * CARD, height];
  } else {
    const width = Math.min(Math.max(w * 0.2, 120), 200);
    mainBounds = [x + PAD, y + PAD, w - 2 * PAD - GAP - width, h - 2 * PAD];
    const mainWidth = main.aspect !== null ? fitted(mainBounds, main.aspect)[2] : mainBounds[2];
    const spare = Math.max(mainBounds[2] - mainWidth, 0) / 2;
    mainBounds = [mainBounds[0] + spare, mainBounds[1], mainWidth, mainBounds[3]];
    strip = [mainBounds[0] + mainWidth + GAP, y + PAD, width, h - 2 * PAD];
    card = [width, width * CARD];
  }

  const along = upright ? strip[2] : strip[3];
  const step = (upright ? card[0] : card[1]) + GAP;
  const perPage = Math.max(Math.floor((along + GAP) / step), 1);
  const pages = Math.max(Math.ceil(others.length / perPage), 1);
  const shownPage = Math.min(Math.max(page, 0), pages - 1);
  const shown = others.slice(shownPage * perPage, (shownPage + 1) * perPage);
  // The strip's cards sit centred along it.
  const used = shown.length * step - GAP;
  const start = (upright ? strip[0] : strip[1]) + Math.max((along - used) / 2, 0);

  const cards = shown.map((tile, i): PlacedTile => {
    const offset = start + i * step;

    return placed(
      tile,
      upright ? [offset, strip[1], card[0], card[1]] : [strip[0], offset, card[0], card[1]],
    );
  });

  const mainRect = main.aspect !== null ? fitted(mainBounds, main.aspect) : mainBounds;

  return {
    ...emptyPlan(),
    tiles: [placed(main, mainRect), ...cards],
    page: shownPage,
    pages,
    stripBeside: !upright,
  };
}

const isRemoteCamera = (tile: PhoneTile) => !tile.key.screen && tile.key.participant !== '';

/** `planned` with the user's camera floating over it. */
function withSelfView(
  planned: CallPlan,
  own: PhoneTile,
  size: [number, number],
  corner: Corner,
  reserve: Reserve,
): CallPlan {
  const rect = selfViewRect(size, own.aspect ?? ownAspect(undefined, size), corner, reserve);

  return { ...planned, tiles: [...planned.tiles, placed(own, rect, true)] };
}

/**
 * The plan of a phone's full video stage of `size` points. `tiles` come screens first and the
 * user's camera last (`callTiles`); `reserve` is what the self-view keeps clear of.
 */
export function planPhoneCall(
  tiles: readonly PhoneTile[],
  size: [number, number],
  layout: CallLayout,
  speaker: string | null,
  page: number,
  corner: Corner,
  reserve: Reserve,
): CallPlan {
  const planned = planStage(tiles, size, layout, speaker, page, corner, reserve);

  // A stage that pages keeps room for the paging row too. Whether it does is decided without
  // that room, so the row showing never undoes the paging that brought it.
  if (planned.pages <= 1 || !reserve.paging) return planned;
  const paged = { ...reserve, bottom: reserve.bottom + PAGER };

  return planStage(tiles, size, layout, speaker, page, corner, paged);
}

function planStage(
  tiles: readonly PhoneTile[],
  size: [number, number],
  layout: CallLayout,
  speaker: string | null,
  page: number,
  corner: Corner,
  reserve: Reserve,
): CallPlan {
  const [w, h] = size;

  if (!Number.isFinite(w) || !Number.isFinite(h) || w <= 0 || h <= 0 || tiles.length === 0)
    return emptyPlan();

  // Tiles stop at the controls; one person alone reaches under them.
  const bounds: Rect = [0, reserve.top, w, Math.max(h - reserve.top - reserve.bottom, 0)];

  if (layout.type === 'Grid') return phoneGrid(tiles, bounds, page);
  const own = tiles.find((tile) => sameTile(tile.key, camera('')));
  const remotes = tiles.filter(isRemoteCamera);
  const shared = tiles.find((tile) => tile.key.screen);
  let main: PhoneTile | undefined;

  if (layout.type === 'Focus') {
    const pin = layout.pin;
    main =
      (pin ? tiles.find((tile) => sameTile(tile.key, pin)) : undefined) ??
      (speaker !== null ? remotes.find((tile) => tile.key.participant === speaker) : undefined) ??
      remotes[0] ??
      shared ??
      tiles[0];
  } else {
    main = shared;
  }

  if (main) {
    const focused = main;
    const others = tiles.filter((tile) => !sameTile(tile.key, focused.key));

    if (others.length === 0) return whole(focused, size);
    const [only] = others;

    // A person with only the user's camera left over: one to one.
    if (!focused.key.screen && others.length === 1 && only && own && sameTile(only.key, own.key))
      return withSelfView(whole(focused, size), own, size, corner, reserve);

    return focusedPlan(focused, others, bounds, page);
  }

  // Auto, nothing shared: by how many other people film or show their face.
  const [first] = remotes;

  if (!first) return own ? whole(own, size) : phoneGrid(tiles, bounds, page);

  if (remotes.length === 1)
    return own ? withSelfView(whole(first, size), own, size, corner, reserve) : whole(first, size);

  if (remotes.length === 2 && own)
    return withSelfView(phoneGrid(remotes, bounds, 0), own, size, corner, reserve);

  return phoneGrid(tiles, bounds, page);
}
