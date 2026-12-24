/** Runs only the first of the ends of an editor. Taking its field away reports a lost focus too. */
export function once(): (how: () => void) => void {
  let done = false;
  return (how) => {
    if (done) return;
    done = true;
    how();
  };
}
