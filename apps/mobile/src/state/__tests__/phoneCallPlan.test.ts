import { camera, type CallTile, type Rect, screen } from '../callLayout';
import {
  fillsStage,
  GAP,
  isPhoneStage,
  MARGIN,
  nearestCorner,
  ownAspect,
  PAD,
  PAGER,
  type PhoneTile,
  planPhoneCall,
  type Reserve,
  selfViewRect,
  UPRIGHT,
} from '../phoneCallPlan';

/** A phone held upright, in points. */
const PHONE: [number, number] = [400, 800];

/** The same phone turned on its side. */
const SIDEWAYS: [number, number] = [800, 400];

const NO_RESERVE: Reserve = { top: 0, bottom: 0, paging: false };

const CONTROLS: Reserve = { top: 0, bottom: 100, paging: true };

const AUTO = { type: 'Auto' } as const;

const tile = (key: CallTile, aspect: number | null = null): PhoneTile => ({ key, aspect });

const self = tile(camera(''), UPRIGHT);

/** Auto on an upright phone, nothing reserved, the self-view in its usual corner. */
function plan(tiles: PhoneTile[]) {
  return planPhoneCall(tiles, PHONE, AUTO, null, 0, 'bottomRight', NO_RESERVE);
}

const rectOf = (planned: ReturnType<typeof plan>, key: CallTile): Rect | undefined =>
  planned.tiles.find((t) => t.key.participant === key.participant && t.key.screen === key.screen)
    ?.rect;

describe('one to one', () => {
  it('the other person should fill the stage edge to edge', () => {
    const planned = plan([tile(camera('grace'), UPRIGHT), self]);
    expect(rectOf(planned, camera('grace'))).toEqual([0, 0, 400, 800]);
  });

  it('the user’s camera should float over the other person', () => {
    const planned = plan([tile(camera('grace')), self]);
    expect(planned.tiles.find((t) => t.key.participant === '')?.inset).toBe(true);
  });

  it('the user’s upright camera should float as an upright card', () => {
    const [, , w, h] = rectOf(plan([tile(camera('grace')), self]), camera('')) ?? [0, 0, 0, 0];
    expect(w / h).toBeCloseTo(UPRIGHT);
  });

  it('a landscape feed should still fill the stage of a one-to-one call', () => {
    const planned = plan([tile(camera('alan'), 16 / 9), self]);
    expect(rectOf(planned, camera('alan'))).toEqual([0, 0, 400, 800]);
  });

  it('the user alone should fill the stage with their own camera', () => {
    expect(rectOf(plan([self]), camera(''))).toEqual([0, 0, 400, 800]);
  });

  it('the other person should still reach under the controls', () => {
    const planned = planPhoneCall(
      [tile(camera('grace')), self],
      PHONE,
      AUTO,
      null,
      0,
      'bottomRight',
      CONTROLS,
    );

    expect(rectOf(planned, camera('grace'))).toEqual([0, 0, 400, 800]);
  });
});

describe('the self-view', () => {
  it('should sit in its corner above the controls', () => {
    const [x, y, w, h] = selfViewRect(PHONE, UPRIGHT, 'bottomRight', CONTROLS);
    expect([x + w, y + h]).toEqual([400 - MARGIN, 800 - 100 - MARGIN]);
  });

  it('should sit in the top left corner once dragged there', () => {
    const [x, y] = selfViewRect(PHONE, UPRIGHT, 'topLeft', CONTROLS);
    expect([x, y]).toEqual([MARGIN, MARGIN]);
  });

  it('should lie down for a camera filming sideways', () => {
    const [, , w, h] = selfViewRect(SIDEWAYS, 16 / 9, 'bottomRight', NO_RESERVE);
    expect(w).toBeGreaterThan(h);
  });

  it('should keep its longer side within 200 points on a large stage', () => {
    const [, , , h] = selfViewRect([590, 1200], UPRIGHT, 'bottomRight', NO_RESERVE);
    expect(h).toBeLessThanOrEqual(200);
  });
});

describe('the user’s camera shape', () => {
  it('should follow a measured shape', () => {
    expect(ownAspect(4 / 3, PHONE)).toBeCloseTo(4 / 3);
  });

  it('should stand upright on an upright phone until measured', () => {
    expect(ownAspect(undefined, PHONE)).toBeCloseTo(UPRIGHT);
  });

  it('should lie down on a phone on its side until measured', () => {
    expect(ownAspect(undefined, SIDEWAYS)).toBeCloseTo(1 / UPRIGHT);
  });
});

describe('groups', () => {
  it('two others should split the stage top and bottom', () => {
    const planned = plan([tile(camera('a')), tile(camera('b')), self]);
    const [a, b] = [rectOf(planned, camera('a')), rectOf(planned, camera('b'))];
    expect([a?.[0], a?.[2], b?.[0], (b?.[1] ?? 0) > (a?.[1] ?? 0)]).toEqual([
      PAD,
      400 - 2 * PAD,
      PAD,
      true,
    ]);
  });

  it('two others should keep the user’s camera floating', () => {
    const planned = plan([tile(camera('a')), tile(camera('b')), self]);
    expect(planned.tiles.find((t) => t.key.participant === '')?.inset).toBe(true);
  });

  it('two others should stand side by side on a phone on its side', () => {
    const planned = planPhoneCall(
      [tile(camera('a')), tile(camera('b')), self],
      SIDEWAYS,
      AUTO,
      null,
      0,
      'bottomRight',
      NO_RESERVE,
    );

    expect(rectOf(planned, camera('a'))?.[1]).toBe(rectOf(planned, camera('b'))?.[1]);
  });

  it('three others and the user should fill a two-by-two grid', () => {
    const planned = plan([tile(camera('a')), tile(camera('b')), tile(camera('c')), self]);
    const columns = new Set(planned.tiles.map((t) => t.rect[0]));
    const rows = new Set(planned.tiles.map((t) => t.rect[1]));
    expect([columns.size, rows.size, planned.tiles.some((t) => t.inset)]).toEqual([2, 2, false]);
  });

  it('a last row of one should stretch across the stage', () => {
    const others = ['a', 'b', 'c', 'd'].map((key) => tile(camera(key)));
    const planned = plan([...others, self]);
    expect(rectOf(planned, camera(''))?.[2]).toBe(400 - 2 * PAD);
  });

  it('more than six should page', () => {
    const others = ['a', 'b', 'c', 'd', 'e', 'f', 'g'].map((key) => tile(camera(key)));
    const planned = plan([...others, self]);
    expect([planned.tiles.length, planned.pages]).toEqual([6, 2]);
  });

  it('the grid should end above the controls', () => {
    const others = ['a', 'b', 'c'].map((key) => tile(camera(key)));
    const planned = planPhoneCall([...others, self], PHONE, AUTO, null, 0, 'bottomRight', CONTROLS);
    const lowest = Math.max(...planned.tiles.map((t) => t.rect[1] + t.rect[3]));
    expect(lowest).toBe(800 - 100 - PAD);
  });

  it('the Grid layout should put the user in the grid even one to one', () => {
    const planned = planPhoneCall(
      [tile(camera('grace')), self],
      PHONE,
      { type: 'Grid' },
      null,
      0,
      'bottomRight',
      NO_RESERVE,
    );

    expect(planned.tiles.map((t) => t.inset)).toEqual([false, false]);
  });
});

describe('a shared screen', () => {
  const shared = [tile(screen('grace'), 16 / 9), tile(camera('grace')), tile(camera('alan')), self];

  it('should take the stage in its own shape', () => {
    const [, , w, h] = rectOf(plan(shared), screen('grace')) ?? [0, 0, 0, 1];
    expect([w, w / h]).toEqual([400 - 2 * PAD, 16 / 9]);
  });

  it('should put everyone’s camera in a strip right below it', () => {
    const planned = plan(shared);
    const [, y, , h] = rectOf(planned, screen('grace')) ?? [0, 0, 0, 0];
    const strip = planned.tiles.slice(1).map((t) => t.rect[1]);
    expect(strip).toEqual(strip.map(() => y + h + GAP));
  });

  it('should show the strip’s cards upright', () => {
    const [, , w, h] = rectOf(plan(shared), camera('alan')) ?? [0, 0, 1, 0];
    expect(h).toBeGreaterThan(w);
  });

  it('should page a strip too long for the stage', () => {
    const others = ['a', 'b', 'c', 'd', 'e'].map((key) => tile(camera(key)));
    expect(plan([tile(screen('a'), 16 / 9), ...others, self]).pages).toBe(2);
  });

  it('of unknown shape should take the room the strip leaves', () => {
    const [, , w] = rectOf(plan([tile(screen('a')), self]), screen('a')) ?? [0, 0, 0];
    expect(w).toBe(400 - 2 * PAD);
  });
});

describe('focus', () => {
  it('should put the pinned person on top with the others in the strip', () => {
    const planned = planPhoneCall(
      [tile(camera('a')), tile(camera('b')), tile(camera('c')), self],
      PHONE,
      { type: 'Focus', pin: camera('b') },
      null,
      0,
      'bottomRight',
      NO_RESERVE,
    );

    expect(planned.tiles[0]?.key).toEqual(camera('b'));
  });

  it('should follow the speaker without a pin', () => {
    const planned = planPhoneCall(
      [tile(camera('a')), tile(camera('b')), self],
      PHONE,
      { type: 'Focus', pin: null },
      'b',
      0,
      'bottomRight',
      NO_RESERVE,
    );

    expect(planned.tiles[0]?.key).toEqual(camera('b'));
  });
});

describe('the stage', () => {
  it('should count as a phone’s below 600 points on its shorter side', () => {
    expect([isPhoneStage([400, 800]), isPhoneStage([800, 1200])]).toEqual([true, false]);
  });

  it('should send a self-view dropped in the upper left half to the top left corner', () => {
    expect(nearestCorner([100, 300], PHONE)).toBe('topLeft');
  });

  it('should send a self-view dropped low on the right to the bottom right corner', () => {
    expect(nearestCorner([300, 700], PHONE)).toBe('bottomRight');
  });

  it('should tell a tile covering it from one inside it', () => {
    expect([fillsStage([0, 0, 400, 800], PHONE), fillsStage([6, 6, 388, 788], PHONE)]).toEqual([
      true,
      false,
    ]);
  });

  it('should plan nothing before it is measured', () => {
    expect(planPhoneCall([self], [0, 0], AUTO, null, 0, 'bottomRight', NO_RESERVE).tiles).toEqual(
      [],
    );
  });
});

describe('paging', () => {
  const crowd = [...['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'].map((id) => tile(camera(id))), self];
  const stage: [number, number] = [390, 712];
  const controls: Reserve = { top: 0, bottom: 82, paging: true };
  const planned = () => planPhoneCall(crowd, stage, AUTO, null, 0, 'bottomRight', controls);

  it('a stage that pages should keep its tiles above the paging row', () => {
    expect(planned().pages).toBeGreaterThan(1);
    const bottom = Math.max(...planned().tiles.map(({ rect: [, y, , h] }) => y + h));
    expect(bottom).toBeLessThanOrEqual(stage[1] - controls.bottom - PAGER);
  });

  it('a stage whose controls hide should not keep room for their paging row', () => {
    const hidden: Reserve = { top: 0, bottom: 0, paging: false };
    const tiles = planPhoneCall(crowd, stage, AUTO, null, 0, 'bottomRight', hidden).tiles;
    const bottom = Math.max(...tiles.map(({ rect: [, y, , h] }) => y + h));
    expect(bottom).toBeGreaterThan(stage[1] - PAGER);
  });
});
