/** Waits until a condition holds. It fails when it does not hold in time, so a test cannot hang. */
export async function until(condition: () => boolean, ms = 3000): Promise<void> {
  const end = Date.now() + ms;
  while (!condition()) {
    if (Date.now() > end) throw new Error("condition was not met in time");
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
}

/**
 * Lets everything that is ready run. For a test that checks something did not happen: nothing can
 * be waited for then, so it gives every pending step its turn first.
 */
export async function settle(): Promise<void> {
  for (let turn = 0; turn < 3; turn += 1) await new Promise((resolve) => setTimeout(resolve, 0));
}
