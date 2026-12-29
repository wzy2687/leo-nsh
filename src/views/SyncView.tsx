import { Scroll, signal, Text, View } from "nsh";
import { Button, Editor } from "nsh/base";
import { Window } from "nsh/desktop";
import { editorFontFamily } from "../settings";
import { store } from "../store";
import { showSettings } from "./SettingsWindow";
import { SyncButton } from "./SyncSettings";

const hint = "text-xs text-muted-foreground";
const label = "text-xs font-medium text-foreground";

export function SyncView() {
  const sync = store.workspaceSync;
  const enabled = () => !!sync.config()?.enabled;
  const status = () => !enabled() ? "Sync is off" : sync.running() ? "Syncing…" :
    sync.error() ? "Offline · retrying" : sync.last() ? "Connected" : "Connecting…";
  const rows = () => {
    const problems = sync.status().problems;
    const pending = new Set(sync.status().pending);
    const waiting = sync.waiting();
    const versions = sync.versions();
    const names = new Set([...Object.keys(problems), ...Object.keys(waiting), ...pending, ...Object.keys(versions)]);
    return Array.from(names, path => {
      const issue = problems[path];
      const conflict = issue?.startsWith('{"error":"Conflicts"');
      const groupConflict = issue?.startsWith(path + ": ") && (issue.includes("overlapping text edits") ||
        issue.includes("no common version") || issue.includes('"error":"Conflicts"'));
      const compare = !waiting[path] && (groupConflict || conflict || issue?.startsWith("no common version") ||
        issue?.startsWith("delete versus edit") || issue?.startsWith("deleted path"));
      return { path, compare, history: !!versions[path], problem: conflict ? "Conflicting edits" : issue,
        note: waiting[path] || (issue ? "Paused" : pending.has(path) ? "Pending" : "Synced · v" + versions[path]) };
    });
  };
  return (
    <View class="flex-1">
      <View class="flex-row items-center gap-1 border-b border-border p-1">
        <Text class="flex-1 px-1 text-xs font-medium text-foreground">{status()}</Text>
        <If when={enabled()}>
          <SyncButton id="sync-now" label="Sync Now" disabled={sync.running()} press={() => void sync.run(true)} />
        </If>
        <SyncButton id="sync-settings" label="Settings" press={() => showSettings("sync")} />
      </View>
      <Scroll class="flex-1" contentClass="gap-1 p-2">
        <If when={!enabled()}>
          <Text class={hint}>Choose a local folder and server in Settings → Sync. Files stay on this device until you enable sync.</Text>
        </If>
        <If when={enabled()}>
          <Text class={hint}>{sync.config()?.name || sync.config()?.server} · {sync.last() || "No successful sync yet"}</Text>
          <If when={!!sync.error()}><Text class="text-xs text-destructive">{sync.error()}</Text></If>
          <If when={!!sync.reviewError()}><Text class="text-xs text-destructive">{sync.reviewError()}</Text></If>
          <Each of={rows()} key={(r) => r.path}>{(row) =>
            <View class="gap-1 border-b border-border py-1">
              <View class="flex-row items-center gap-1">
                <Text class="flex-1 text-xs text-foreground">{row().path}</Text>
                {row().compare ?
                  <SyncButton id={"compare-" + row().path} label="Compare" disabled={sync.running()} press={() => void sync.compare(row().path)} />
                  : <Text class={hint}>{row().note}</Text>}
                <If when={row().history}>
                  <SyncButton id={"history-" + row().path} label="History" disabled={sync.running()} press={() => void sync.showHistory(row().path)} />
                </If>
              </View>
              <If when={!!row().problem}>
                <Text class="text-xs text-destructive">{row().problem}</Text>
              </If>
            </View>
          }</Each>
        </If>
      </Scroll>
    </View>
  );
}

function ReadPane(props: { title: string; value: string | null }) {
  return (
    <View class="flex-1 gap-1">
      <Text class={label}>{props.title}</Text>
      <Editor readOnly value={props.value ?? "(absent)"} softWrap fontFamily={editorFontFamily()}
        accessibilityLabel={props.title} class="flex-1 rounded-md border border-border bg-muted/30" />
    </View>
  );
}

// This window is a temporary outline. It never becomes an executable Leo
// document, a member of the session, or an auto-save target.
function Comparison() {
  const sync = store.workspaceSync;
  const doc = sync.review()!;
  const selected = signal(0);
  const current = () => doc.fields[selected()];
  const results = doc.fields.map(f => signal(f.local ?? f.remote ?? ""));
  const chosen = doc.fields.map(() => signal(false));
  const all = () => chosen.every(x => x());
  function take(value: string) {
    results[selected()].set(value);
    chosen[selected()].set(true);
  }
  const apply = (action: string) => void sync.resolve(action, results.map(v => v()));
  const done = () => sync.review.set(null);
  return (
    <View class="flex-1 bg-background">
      <View class="gap-1 border-b border-border px-4 py-3">
        <Text role="header" class="text-sm font-semibold text-foreground">{doc.path}</Text>
        <Text class={hint}>{doc.whole ? "Whole-file comparison · " + JSON.stringify(doc.reason) :
          "Resolve each field. Other edits merge automatically."}</Text>
      </View>
      <View class="flex-1 flex-row">
        <Scroll class="w-48 border-r border-border bg-muted/30" contentClass="gap-1 p-2">
          <Text class={label}>@conflicts · {doc.fields.length}</Text>
          <Each of={doc.fields}>{(entry, index) =>
            <Button class="gap-1 rounded-md p-2 hover:bg-accent" classList={{ "bg-accent": selected() === index() }}
              onPress={() => selected.set(index())}>
              <Text class={label}>{chosen[index()]() ? "✓ " : ""}{entry().label} · {entry().field}</Text>
              <Text class={hint}>{entry().gnx} {entry().position ?? ""}</Text>
            </Button>
          }</Each>
        </Scroll>
        <View class="flex-1 gap-2 p-3">
          <Each of={[selected()]} key={i => String(i)}>{() =>
            <View class="flex-1 gap-2">
              <View class="flex-1 flex-row gap-2">
                <ReadPane title={"Local · " + doc.local_device.slice(0, 8)} value={current().local} />
                <ReadPane title={"Remote · " + doc.device.slice(0, 8) + " · v" + doc.revision} value={current().remote} />
              </View>
              <View class="flex-1 flex-row gap-2">
                <ReadPane title={doc.base_revision ? "Base · v" + doc.base_revision : "No common version"} value={current().base} />
                <View class="flex-1 gap-1">
                  <Text class={label}>Result · editable</Text>
                  <Editor testID="sync-result" value={results[selected()]()} softWrap fontFamily={editorFontFamily()}
                    onChange={({ value }) => take(value)} accessibilityLabel="Result" class="flex-1 rounded-md border border-primary" />
                </View>
              </View>
            </View>
          }</Each>
          <View class="flex-row gap-2">
            <SyncButton id="sync-local" label={current().local === null ? "Accept Local Deletion" : "Use Local"}
              disabled={sync.running()} press={() => doc.whole ? apply("local") : take(current().local!)} />
            <SyncButton id="sync-remote" label={current().remote === null ? "Accept Remote Deletion" : "Use Remote"}
              disabled={sync.running()} press={() => doc.whole ? apply("remote") : take(current().remote!)} />
            <If when={!doc.deleted && !!doc.local_digest}>
              <SyncButton id="sync-both" label="Keep Both Files" disabled={sync.running()} press={() => apply("both")} />
            </If>
          </View>
        </View>
      </View>
      <View class="flex-row items-center gap-2 border-t border-border p-3">
        <Text class="flex-1 text-xs text-muted-foreground">{sync.reviewError() || (doc.whole ?
          "Use Local or Use Remote selects that entire file. Keep Both saves a separate local copy." :
          "Keep Both saves the complete local file separately and takes the remote file.")}</Text>
        <SyncButton id="sync-cancel" label="Cancel" disabled={sync.running()} press={done} />
        <SyncButton id="sync-apply" label="Apply & Sync" primary disabled={sync.running() || !all()} press={() => apply(doc.whole ? "xml" : "fields")} />
      </View>
    </View>
  );
}

function History() {
  const sync = store.workspaceSync;
  const h = () => sync.history()!;
  const confirm = signal(false);
  const summary = () => h().members.map(m =>
    m.path + "   v" + m.current + " → v" + m.revision + (m.deleted ? "   (delete)" : "") + "\n" + m.diff
  ).join("\n\n");
  return (
    <View class="flex-1 bg-background">
      <View class="gap-1 border-b border-border px-4 py-3">
        <Text role="header" class="text-sm font-semibold text-foreground">{h().path} · current v{h().head}</Text>
        <Text class={hint}>Select a version to compare it with the current server version. Restoring creates a new version for the entire group.</Text>
      </View>
      <View class="flex-1 flex-row">
        <Scroll class="w-60 border-r border-border bg-muted/30" contentClass="gap-1 p-2">
          <Each of={h().versions} key={v => v.revision}>{v =>
            <Button testID={"version-" + v().revision} disabled={sync.running()} class="gap-1 rounded-md p-2 hover:bg-accent"
              classList={{ "bg-accent": h().selected === v().revision }}
              onPress={() => { confirm.set(false); void sync.showHistory(h().path, v().revision); }}>
              <Text class={label}>v{v().revision} · {v().digest ? v().size + " bytes" : "Deleted"}</Text>
              <Text class={hint}>{new Date(v().created_at * 1000).toLocaleString()} · {v().device_id.slice(0, 8)}</Text>
            </Button>
          }</Each>
        </Scroll>
        <View class="flex-1 gap-2 p-3">
          <Text class={label}>{h().selected ? "Selected v" + h().selected + " · " + h().members.length + " file(s)" : "Select a version"}</Text>
          <Each of={[h()]} key={item => item.selected ?? 0}>{() =>
            <Editor testID="history-diff" readOnly softWrap value={summary()} fontFamily={editorFontFamily()}
              accessibilityLabel="Version differences" class="flex-1 rounded-md border border-border" />
          }</Each>
        </View>
      </View>
      <View class="flex-row items-center gap-2 border-t border-border p-3">
        <Text class="flex-1 text-xs text-muted-foreground">{sync.reviewError() || (confirm() ?
          "Restore all listed files, including deletions? Other devices will receive this change." : "Save and sync local changes before restoring.")}</Text>
        <SyncButton id="history-close" label="Close" disabled={sync.running()} press={() => sync.history.set(null)} />
        <SyncButton id="history-restore" label={confirm() ? "Confirm Restore" : "Restore as New Version"} primary
          disabled={sync.running() || !h().selected || h().head === h().selected}
          press={() => { if (confirm()) void sync.restoreVersion(); else confirm.set(true); }} />
      </View>
    </View>
  );
}

export function SyncReviewWindow() {
  const sync = store.workspaceSync;
  return (
    <Window id="sync-review" parent="main" title={sync.history() ? "Version History" : "Resolve Sync Conflicts"} open={!!sync.review() || !!sync.history()}
      defaultSize={{ width: 1080, height: 730 }} minSize={{ width: 820, height: 500 }}
      onOpenChange={({ open }) => { if (!open) { sync.review.set(null); sync.history.set(null); } }}>
      <If when={!!sync.history()}><History /></If>
      <If when={!!sync.review()}><Comparison /></If>
    </Window>
  );
}
