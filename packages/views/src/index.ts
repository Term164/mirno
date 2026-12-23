export { default as Mark } from "./components/Mark.svelte";
export { default as Wordmark } from "./components/Wordmark.svelte";
export { default as TargetBadge } from "./components/TargetBadge.svelte";
export { default as ResultGrid } from "./components/ResultGrid.svelte";
export { default as ResultChart } from "./components/ResultChart.svelte";
export { default as SqlView } from "./components/SqlView.svelte";
export { default as ProvenanceLine } from "./components/ProvenanceLine.svelte";
export { default as StateNotice } from "./components/StateNotice.svelte";
export { default as ChangeReviewCard } from "./components/ChangeReviewCard.svelte";
export { default as RowChanges } from "./components/RowChanges.svelte";
export { default as ReceiptCard } from "./components/ReceiptCard.svelte";
export type { ReviewMode } from "./components/review";

export { PagedRows, GeneratedRows, type RowSource } from "./grid/rows.svelte";
export { CellEdits, type EditedCell, type GridEditing } from "./grid/edits.svelte";
export { editedText } from "./grid/announce";
export * from "./plain";
export {
  approveLabel,
  changeVerb,
  recoverySentence,
  reviewHeading,
  pluralRows,
  daysInWords,
} from "./format/review";
export { receiptCopy } from "./format/receipt";
export {
  dialectLabel,
  mirnoEditorTheme,
  mirnoHighlighting,
  sqlDialect,
  sqlLanguage,
} from "./sql/theme";
export { attachEditorHost, type EditorHost } from "./sql/shadow";
export { keywordsFor, sqlCompletion, tablesInScope } from "./sql/complete";
export { GridController, type GridInputs } from "./grid/controller.svelte";
