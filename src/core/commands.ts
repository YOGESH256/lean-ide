// Central command registry. Every action in the app goes through here so the palette
// can reach all of it (Principle 3). Menus and buttons call these same commands.

import { signal } from "./store";

export interface Command {
  id: string;
  title: string;
  /** Group shown in the palette: "Lean IDE", "Files", "Lessons", or the pack name. */
  group: string;
  /** Who registered it; used for bulk disposal (e.g. "pack"). Display group is separate. */
  owner?: string;
  shortcut?: string;
  /** Icon name from icons.ts; defaults to the group's icon. */
  icon?: string;
  /** Feature gate id; hidden until unlocked. */
  feature?: string;
  /** Return false to hide the command right now (e.g. "Stop" when nothing runs). */
  when?: () => boolean;
  run: () => void | Promise<void>;
}

const registry = new Map<string, Command>();
export const commandsVersion = signal(0);

export function registerCommand(cmd: Command): () => void {
  registry.set(cmd.id, cmd);
  commandsVersion.update((v) => v + 1);
  return () => {
    registry.delete(cmd.id);
    commandsVersion.update((v) => v + 1);
  };
}

export function registerCommands(cmds: Command[]): () => void {
  const disposers = cmds.map(registerCommand);
  return () => disposers.forEach((d) => d());
}

export function unregisterOwner(owner: string): void {
  for (const [id, c] of registry) if (c.owner === owner) registry.delete(id);
  commandsVersion.update((v) => v + 1);
}

export function allCommands(): Command[] {
  return [...registry.values()];
}

export async function runCommand(id: string): Promise<boolean> {
  const cmd = registry.get(id);
  if (!cmd) return false;
  await cmd.run();
  return true;
}

/** Parse "Mod-Shift-K" style shortcuts against a keyboard event. */
const IS_MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

/** Parse "Mod-Shift-K" style shortcuts. Mod is ⌘ on macOS and Ctrl elsewhere; Ctrl is always Ctrl. */
export function matchesShortcut(shortcut: string, e: KeyboardEvent, isMac = IS_MAC): boolean {
  const parts = shortcut.split("-");
  const key = parts.pop()!.toLowerCase();
  const wantMod = parts.includes("Mod");
  const wantCtrl = parts.includes("Ctrl");
  const wantShift = parts.includes("Shift");
  const wantAlt = parts.includes("Alt");
  const wantMeta = isMac ? wantMod : false;
  const wantCtrlKey = isMac ? wantCtrl : wantMod || wantCtrl;
  if (wantMeta !== e.metaKey) return false;
  if (wantCtrlKey !== e.ctrlKey) return false;
  if (wantShift !== e.shiftKey) return false;
  if (wantAlt !== e.altKey) return false;
  const k = e.key.toLowerCase();
  if (key === "enter") return k === "enter";
  if (key === "escape") return k === "escape";
  if (key === "tab") return k === "tab";
  return k === key;
}
