/**
 * The parts without a component: what a value, a target or a chart means, before it is drawn.
 * A pure helper belongs here when nothing it imports is a component; the index re-exports this file.
 */

export {
  CHART_NEEDS,
  buildChartModel,
  type ChartBuild,
  type ChartModel,
  type ChartSeries,
  type SeriesModel,
} from "./chart/model";
export {
  isMonoColumn,
  displayCell,
  formatBytes,
  formatCount,
  signedNumber,
  isNumericType,
  alignmentFor,
  counted,
  pluralRows,
  type CellDisplay,
} from "./format/cell";
export { formatCountdown, formatDuration, formatElapsed, formatUtc } from "./format/time";
export { inert } from "./format/inert";
export { trackPointer, type PointerTrack } from "./drag";
export { isComposing, nextIndex, type ListKey, type ListNavigation } from "./keys";
export { roving, type RovingOptions } from "./roving";
export { seriesStyle, type SeriesColour, type SeriesMarker, type SeriesStyle } from "./chart/style";
export { valueAxis, type ValueAxis } from "./chart/ticks";
export { ColumnTypeScanner, ScannedColumns } from "./format/infer";
export {
  presentTarget,
  environmentLabel,
  repeatsEnvironment,
  shortUtcDate,
  type TargetPresentation,
} from "./format/target";
export { quoteIdentifier } from "./sql/quote";
export {
  actionWords,
  approveLabel,
  changedRows,
  filledInSentence,
  recoverySentence,
  reviewHeading,
  daysInWords,
} from "./format/review";
export { receiptCopy } from "./format/receipt";
export { editedText } from "./grid/announce";
export { EDIT_KEY, keyHelp, keyHelpLines, keyShortcuts } from "./grid/keys";
export type { NoticeAction, NoticeTone } from "./components/notice";
export {
  SYNTAX_COLORS,
  THEME_COLORS,
  TONES,
  syntaxColor,
  type Hex,
  type SyntaxColor,
  type Theme,
  type ThemeColor,
  type ThemeKind,
  type Tone,
} from "./theme/model";
export { BUILT_IN_THEMES, ownTheme } from "./theme/themes";
export { problemText, themeProblems, type ThemeProblem } from "./theme/check";
export { THEME_PROPERTIES, themeProperties } from "./theme/css";
export {
  isCustomTheme,
  parseThemeFile,
  readTheme,
  themeFile,
  themeFileText,
  type ThemeFileResult,
} from "./theme/file";
