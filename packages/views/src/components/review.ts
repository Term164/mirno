/**
 * The caller has to choose how a change review behaves, so a window that forgets the choice fails
 * the type check. "inspect" shows the same facts with no approve button. "ask" is for the review
 * window only: its button asks for the system dialog, and that dialog approves.
 */
export type ReviewMode =
  | { mode: "inspect"; onOpenReview?: () => void }
  | {
      mode: "ask";
      onAsk: () => void;
      /** The system dialog is open or the change is being applied. */
      waiting: boolean;
      /** Something else is being asked. Nothing can be pressed, and no dialog is open. */
      busy?: boolean;
      /** Try the change somewhere else first. Stands between Cancel and the approval. */
      tests?: readonly { label: string; onclick: () => void }[];
    };
