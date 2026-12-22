import values from "../../../config/defaults.json";

/** Initial product choices shared with the Rust service. Edit `config/defaults.json`, not this file. */
export const defaults = values;
export type ShortcutName = keyof typeof values.shortcuts;
