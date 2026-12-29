/**
 * What the permission prompt for an outline's own save hooks says.
 *
 * The prompt asks the user to trust scripts, so it lists them: when each runs, which node declares
 * it, whose script it is and how the script begins. The list is made from the very snapshot the
 * answer is given for (`pendingSaveHooks`), so what is shown is what is trusted.
 */

interface Script {
  language: string;
  code: string;
}

/** A hook as the core's snapshot has it. */
export interface SnapshotHook {
  tag: "save1" | "save2";
  action:
    | ({ kind: "script" } & Script)
    | { kind: "command"; name: string; script: Script; params?: { args?: unknown[]; output?: string | null } }
    | { kind: "invalid"; reason: string }
    | { kind: "missing"; call: string };
  owner: string | null;
}

/** What the core adds for the prompt (`pendingSaveHookNotes`), in the snapshot's order. */
export interface HookNote {
  place: string;
  settings: boolean;
  source: string;
}

/** A system alert has no scrolling of its own on every platform: show the start of each script. */
const MAX_HOOKS = 6;
/** Before a line of code. The alert drops spaces at the start of a line, so a mark sets code apart. */
const CODE = "│ ";
const MAX_LINES = 4;
const MAX_COLUMNS = 96;

const LANGUAGES: Record<string, string> = { javascript: "JavaScript", typescript: "TypeScript", python: "Python" };

function clip(text: string, max = MAX_COLUMNS): string {
  const line = text.replace(/\t/g, "  ");
  return line.length > max ? line.slice(0, max - 1) + "…" : line;
}

function excerpt(code: string): string[] {
  const lines = code.split(/\r?\n/).filter((line) => line.trim() !== "");
  const shown = lines.slice(0, MAX_LINES).map((line) => CODE + clip(line));
  const rest = lines.length - shown.length;
  if (rest > 0) shown.push(`${CODE}… ${rest} more ${rest === 1 ? "line" : "lines"}`);
  return shown;
}

function where(note: HookNote | undefined): string {
  const name = clip(note?.place || "untitled node", 48);
  return note?.settings ? `@settings › ${name}` : `node “${name}”`;
}

function entry(hook: SnapshotHook, note: HookNote | undefined, n: number): string[] {
  const head = `${n}. ${hook.tag === "save1" ? "Before saving" : "After saving"}, in ${where(note)}`;
  const action = hook.action;
  if (action.kind === "invalid") return [head, CODE + "cannot run: " + clip(action.reason)];
  // Defined on another computer, perhaps: the save goes on without it.
  if (action.kind === "missing") return [head, CODE + "skipped, unknown command: " + clip(action.call)];
  if (action.kind === "script") {
    return [`${head} (${LANGUAGES[action.language] ?? action.language})`, ...excerpt(action.code)];
  }
  const args = (action.params?.args ?? []).map((arg) => JSON.stringify(arg)).join(", ");
  const call = clip(`${action.name}(${args})`, 64);
  const output = action.params?.output ? ["→ writes " + action.params.output] : [];
  // LeoNSH's own script and the user's own are not the outline's to change: name them, show
  // only what they write. The outline's own script is listed like any other.
  if (note?.source === "builtin") return [`${head}: ${call}, built into LeoNSH`, ...output];
  if (note?.source === "personal") return [`${head}: ${call}, from your personal settings`, ...output];
  const language = LANGUAGES[action.script.language] ?? action.script.language;
  return [`${head}: ${call}, this outline’s own @command (${language})`, ...output, ...excerpt(action.script.code)];
}

/** The list of scripts for the prompt: a count, then every hook with the start of its code. */
export function describeSaveHooks(hooks: SnapshotHook[], notes: HookNote[]): string {
  const running = hooks.filter((hook) => hook.action.kind !== "missing").length;
  const count = running === 1 ? "1 script of this outline will run:" : `${running} scripts of this outline will run:`;
  const lines = [count];
  hooks.slice(0, MAX_HOOKS).forEach((hook, i) => lines.push(...entry(hook, notes[i], i + 1)));
  const rest = hooks.length - MAX_HOOKS;
  if (rest > 0) lines.push(`… and ${rest} more. Choose Cancel to read them in the outline first.`);
  return lines.join("\n");
}
