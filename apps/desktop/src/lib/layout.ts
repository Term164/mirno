import { defaults } from "@mirno/contracts";

export interface LayoutConfig {
  railPx: number;
  agentPx: number;
  centerMinPx: number;
  collapseAgentBelowPx: number;
  collapseRailBelowPx: number;
  railMinPx: number;
  railMaxPx: number;
  agentMinPx: number;
  agentMaxPx: number;
}

export const layoutConfig: LayoutConfig = defaults.layout;

export const RAIL_RANGE = {
  min: defaults.layout.railMinPx,
  max: defaults.layout.railMaxPx,
} as const;
export const AGENT_RANGE = {
  min: defaults.layout.agentMinPx,
  max: defaults.layout.agentMaxPx,
} as const;
/** Pixels a splitter moves per arrow key, and with Shift held. */
export const SPLIT_STEP_PX = {
  normal: defaults.layout.splitStepPx,
  large: defaults.layout.splitStepLargePx,
} as const;
export const EDITOR_MIN_PX = defaults.layout.editorMinPx;
export const RESULTS_MIN_PX = defaults.layout.resultsMinPx;
/** Fraction of the centre column given to the editor above the results. */
export const SPLIT_RANGE = {
  min: defaults.layout.editorSplitMin,
  max: defaults.layout.editorSplitMax,
} as const;

export interface SavedLayout {
  railPx: number;
  agentPx: number;
  /** Null until the person has opened or closed the pane themselves. */
  railOpen: boolean | null;
  agentOpen: boolean | null;
  editorSplit: number;
}

export function defaultLayout(config: LayoutConfig = layoutConfig): SavedLayout {
  return {
    railPx: config.railPx,
    agentPx: config.agentPx,
    railOpen: null,
    agentOpen: null,
    editorSplit: defaults.layout.editorSplit,
  };
}

export interface ComputedLayout {
  railPx: number;
  agentPx: number;
  railDocked: boolean;
  agentDocked: boolean;
  centerPx: number;
}

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);

function rangeOf(which: "rail" | "agent", config: LayoutConfig): { min: number; max: number } {
  return which === "rail"
    ? { min: config.railMinPx, max: config.railMaxPx }
    : { min: config.agentMinPx, max: config.agentMaxPx };
}

export function clampSaved(saved: SavedLayout, config: LayoutConfig = layoutConfig): SavedLayout {
  const rail = rangeOf("rail", config);
  const agent = rangeOf("agent", config);
  return {
    ...saved,
    railPx: clamp(Math.round(saved.railPx), rail.min, rail.max),
    agentPx: clamp(Math.round(saved.agentPx), agent.min, agent.max),
    editorSplit: clamp(saved.editorSplit, SPLIT_RANGE.min, SPLIT_RANGE.max),
  };
}

/**
 * What the person saved, with the agent pane closed while there is no conversation to show beside
 * the data. Once the person has opened or closed the pane, that decides.
 */
export function withConversation(saved: SavedLayout, hasConversation: boolean): SavedLayout {
  return saved.agentOpen === null && !hasConversation ? { ...saved, agentOpen: false } : saved;
}

/**
 * Decides which panes are docked. A pane below its collapse width stays collapsed unless the
 * person opened it and the saved sizes still leave the centre at its minimum width. A pane the
 * person closed stays closed at any width.
 */
export function computeLayout(
  width: number,
  saved: SavedLayout,
  config: LayoutConfig = layoutConfig,
): ComputedLayout {
  const sizes = clampSaved(saved, config);
  const wantsRail = saved.railOpen ?? width >= config.collapseRailBelowPx;
  const wantsAgent = saved.agentOpen ?? width >= config.collapseAgentBelowPx;

  let railDocked = wantsRail;
  let agentDocked = wantsAgent;
  if (saved.railOpen === null && width < config.collapseRailBelowPx) railDocked = false;
  if (saved.agentOpen === null && width < config.collapseAgentBelowPx) agentDocked = false;

  // A pane opened by hand below its collapse width must fit, or it becomes an overlay.
  if (width < config.collapseRailBelowPx && railDocked && sizes.railPx + config.centerMinPx > width)
    railDocked = false;
  if (width < config.collapseAgentBelowPx && agentDocked) {
    const used = (railDocked ? sizes.railPx : 0) + sizes.agentPx + config.centerMinPx;
    if (used > width) agentDocked = false;
  }

  let railPx = railDocked ? sizes.railPx : 0;
  let agentPx = agentDocked ? sizes.agentPx : 0;
  let centerPx = width - railPx - agentPx;
  // Shrink the agent first, then the rail, to protect the centre.
  if (centerPx < config.centerMinPx && agentDocked) {
    agentPx = Math.max(config.agentMinPx, agentPx - (config.centerMinPx - centerPx));
    centerPx = width - railPx - agentPx;
  }
  if (centerPx < config.centerMinPx && railDocked) {
    railPx = Math.max(config.railMinPx, railPx - (config.centerMinPx - centerPx));
    centerPx = width - railPx - agentPx;
  }
  return { railPx, agentPx, railDocked, agentDocked, centerPx };
}

/** Width a pane may take so the centre keeps its minimum. */
export function maxPaneWidth(
  which: "rail" | "agent",
  width: number,
  current: ComputedLayout,
  config: LayoutConfig = layoutConfig,
): number {
  const other = which === "rail" ? current.agentPx : current.railPx;
  const range = rangeOf(which, config);
  return clamp(width - other - config.centerMinPx, range.min, range.max);
}

export function resizePane(
  saved: SavedLayout,
  which: "rail" | "agent",
  next: number,
  width: number,
  current: ComputedLayout,
  config: LayoutConfig = layoutConfig,
): SavedLayout {
  const range = rangeOf(which, config);
  const limit = Math.min(range.max, maxPaneWidth(which, width, current, config));
  const value = clamp(Math.round(next), range.min, Math.max(range.min, limit));
  return which === "rail" ? { ...saved, railPx: value } : { ...saved, agentPx: value };
}
