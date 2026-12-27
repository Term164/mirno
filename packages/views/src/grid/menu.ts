import type { GridMenuItem } from "../components/GridMenu.svelte";
import { inert } from "../format/inert";
import { deleteLabel, directionWord } from "./announce";
import type { GridController } from "./controller.svelte";
import { EDIT_KEY, FOLLOW_KEYS_SHOWN, isMac } from "./keys";
import type { CellPosition, SortDirection } from "./model";

const mod = isMac ? "⌘" : "Ctrl+";

/** What can be done with a cell, and with the selection it is a part of. */
export function cellMenuItems(g: GridController, at: CellPosition): GridMenuItem[] {
  const { clipboard, bounds, editing } = g;
  const many = bounds !== null && (bounds.top !== bounds.bottom || bounds.left !== bounds.right);
  const name = inert(g.columns[at.col]?.name ?? "column");
  const sort = (direction: SortDirection): GridMenuItem => ({
    label: `Sort by ${name}, ${directionWord(direction)}`,
    run: () => g.sortBy(at.col, direction),
  });
  const items: GridMenuItem[] = [
    { label: "Copy value", run: () => void clipboard.write(clipboard.cell(at)) },
    { label: "Copy row", run: () => void clipboard.write(clipboard.row(at, false)) },
    { label: "Copy row with headers", run: () => void clipboard.write(clipboard.row(at, true)) },
  ];
  if (many)
    items.push(
      {
        label: "Copy selection",
        keys: `${mod}C`,
        group: true,
        run: () => void clipboard.write(clipboard.selection(false)),
      },
      {
        label: "Copy selection for spreadsheets",
        run: () => void clipboard.write(clipboard.selection(true, true)),
      },
    );
  items.push({ label: "Inspect value", keys: "Enter", group: true, run: () => g.inspect(at) });
  if (editing) items.push({ label: "Edit value", keys: EDIT_KEY, run: () => g.editor.edit(at) });
  if (g.canFollow)
    items.push({
      label: "Follow this row",
      keys: FOLLOW_KEYS_SHOWN,
      group: true,
      run: () => g.follow(at.row),
    });
  items.push({ ...sort("asc"), group: true }, sort("desc"));
  if (editing?.onDelete)
    items.push({
      label: deleteLabel(g.editor.selectedRows),
      group: true,
      run: () => g.editor.deleteRows(),
    });
  return items;
}
