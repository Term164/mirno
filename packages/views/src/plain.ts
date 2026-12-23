/** The parts without a component: what a value, a target or a chart means, before it is drawn. */

export { buildChartModel, type ChartBuild, type ChartModel, type ChartSeries } from "./chart/model";
export {
  displayCell,
  formatBytes,
  formatCount,
  signedNumber,
  isNumericType,
  alignmentFor,
  type CellDisplay,
} from "./format/cell";
export { formatCountdown, formatDuration, formatUtc } from "./format/time";
export { inert } from "./format/inert";
export { trackPointer, type PointerTrack } from "./drag";
export { isComposing, isListKey, nextIndex, type ListKey, type ListNavigation } from "./keys";
export { roving, type RovingOptions } from "./roving";
export { seriesStyle, type SeriesColour, type SeriesMarker, type SeriesStyle } from "./chart/style";
export { ColumnTypeScanner, ScannedColumns } from "./format/infer";
export {
  presentTarget,
  environmentLabel,
  permissionLabel,
  repeatsEnvironment,
  shortUtcDate,
  type TargetPresentation,
} from "./format/target";
export { quoteIdentifier } from "./sql/quote";
export type { NoticeAction, NoticeTone } from "./components/notice";
