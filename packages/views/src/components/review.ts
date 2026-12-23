/**
 * The caller has to choose how a change review behaves. "approve" is the trusted review. "inspect"
 * shows the same facts with no approve button, for windows that cannot authorize anything. There is
 * no default, so a window that forgets the choice fails the type check instead of showing Approve.
 */
export type ReviewMode =
  | {
      mode: "approve";
      onApprove: () => void;
      /** Test on a dump is offered only when a dump of this target exists. */
      onTestOnDump?: () => void;
      canTestOnDump?: boolean;
      testOnDumpReason?: string | undefined;
    }
  | { mode: "inspect"; onOpenReview?: () => void };
