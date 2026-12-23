/**
 * The caller has to choose how a change review behaves, so a window that forgets the choice fails
 * the type check. The only choice is "inspect": the same facts with no approve button. Approval
 * happens in a window that holds that authority, never in one that only shows the change.
 */
export type ReviewMode = { mode: "inspect"; onOpenReview?: () => void };
