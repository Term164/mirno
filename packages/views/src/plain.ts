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
export { inert } from "./format/inert";
export { ColumnTypeScanner, ScannedColumns } from "./format/infer";
export {
  presentTarget,
  environmentLabel,
  permissionLabel,
  shortUtcDate,
  type TargetPresentation,
} from "./format/target";
