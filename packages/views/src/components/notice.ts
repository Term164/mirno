export type NoticeTone = "neutral" | "info" | "review" | "production" | "success";

export interface NoticeAction {
  label: string;
  onclick: () => void;
  disabled?: boolean;
  /** Why the action is disabled, shown beside it and as a tooltip. */
  reason?: string;
  /** What the action does, as a tooltip, where its name alone does not say what it costs. */
  title?: string | undefined;
}
