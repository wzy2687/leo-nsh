import { signal, Text, View } from "nsh";
import { Button, Input, Switch } from "nsh/base";
import { NativeDialogs } from "leonsh-native";
import { store } from "../store";
import type { SyncLimits } from "../workspaceSync";

function limitsText(limits?: SyncLimits) {
  return limits ? `Server limits · ${limits.max_file_mib} MiB per file · ${limits.max_group_mib} MiB per group` : "";
}

const field = "h-8 flex-1 rounded-md border border-input bg-background px-2 text-sm text-foreground focus-visible:border-ring";
const label = "text-xs font-medium text-foreground";
const hint = "text-xs text-muted-foreground";

export function SyncButton(props: { id: string; label: string; primary?: boolean; disabled?: boolean; press: () => void }) {
  return (
    <Button testID={props.id} accessibilityLabel={props.label} onPress={props.press} disabled={props.disabled}
      class="h-7 items-center justify-center rounded-md px-2.5 hover:opacity-80 disabled:opacity-40 focus-visible:outline-2 focus-visible:outline-ring"
      classList={{ "bg-primary": !!props.primary, "border border-border bg-background": !props.primary }}>
      <Text class="text-xs font-medium" classList={{ "text-primary-foreground": !!props.primary, "text-foreground": !props.primary }}>{props.label}</Text>
    </Button>
  );
}

function Option(props: { id?: string; title: string; checked: boolean; change: (on: boolean) => void }) {
  return (
    <View class="flex-row items-center gap-2">
      <Switch testID={props.id} checked={props.checked} onChange={({ checked }) => props.change(checked)} accessibilityLabel={props.title}
        class="h-6 justify-center" trackClass="h-5 w-9 justify-center rounded-full bg-input px-0.5 checked:bg-primary"
        thumbClass="size-4 rounded-full bg-background shadow-sm checked:translate-x-4" />
      <Text class={label}>{props.title}</Text>
    </View>
  );
}

export function SyncSettings() {
  const sync = store.workspaceSync;
  const config = sync.config;
  const root = signal(config()?.root ?? "");
  const server = signal(config()?.server ?? "");
  const name = signal(config()?.name ?? "");
  const extras = signal(config()?.scope?.extras ?? false);
  const exclude = signal(config()?.scope?.exclude ?? "");
  const scope = () => ({ extras: extras(), exclude: exclude().trim() });
  const token = signal("");
  const pending = signal(false);
  const note = signal("");
  const failure = signal("");
  const plan = signal<Awaited<ReturnType<typeof sync.request>> | null>(null);
  const enabled = () => !!config()?.enabled;
  const credentials = () => !!server().trim() && /^[a-f0-9]{64}$/i.test(token().trim());
  const invalidate = () => { plan.set(null); note.set(""); failure.set(""); };
  const key = () => JSON.stringify([root(), server(), token(), scope()]);
  async function run(task: () => Promise<void>) {
    if (pending()) return;
    pending.set(true);
    failure.set("");
    try { await task(); } catch (e) { failure.set(String(e)); } finally { pending.set(false); }
  }
  async function setup(action: "test" | "preview" | "enable") {
    const previous = key();
    const form = { root: root().trim(), server: server().trim(), token: token().trim(), scope: scope() };
    const identity = plan()?.identity;
    if (action === "enable" && !identity) return;
    if (action !== "enable") invalidate();
    const result = await sync.request({ action, ...form, identity });
    if (previous !== key()) return;
    if (result.error) throw new Error(result.error);
    if (action === "enable" && result.id && identity) {
      await sync.configure({ id: result.id, identity, name: name().trim(), root: form.root, server: form.server,
        upload: true, refresh: true, enabled: true, scope: form.scope });
      token.set("");
      invalidate();
      store.lowerTab.set("sync");
    } else {
      const limits = result.limits ? "\n" + limitsText(result.limits) : "";
      note.set("Connected · Workspace " + result.identity?.workspace_id + limits);
      if (action === "preview") plan.set(result);
    }
  }
  function update(change: { enabled?: boolean; upload?: boolean; refresh?: boolean; name?: string }) {
    const current = config();
    if (current) void run(async () => {
      await sync.configure({ ...current, ...change });
      invalidate();
      token.set("");
    });
  }

  return (
    <View class="gap-3">
      <View class="flex-row items-center gap-2">
        <Text role="header" class="flex-1 text-base font-semibold text-foreground">Workspace sync</Text>
        <Text testID="sync-state" class="text-xs font-medium text-muted-foreground">{enabled() ? "Enabled" : "Off"}</Text>
      </View>
      <Text class={hint}>By default only standalone .leo files participate. Scope settings stay on this device.</Text>
      <If when={!!config()}>
        <View class="gap-2 rounded-md border border-border bg-card p-3">
          <Text class={label}>{config()?.name || "This device"} · {config()?.identity.device_id.slice(0, 8)}</Text>
          <Text class={hint}>{config()?.root}</Text>
          <Text class={hint}>{config()?.server}</Text>
          <Text class={hint}>Workspace {config()?.identity.workspace_id}</Text>
          <If when={!!sync.status().limits}>
            <Text class={hint}>{limitsText(sync.status().limits)}</Text>
          </If>
          <Text class={hint}>{config()?.scope?.extras ? "Outlines, source files and attachments" : "Standalone .leo files"}{config()?.scope?.exclude ? " · Excluding " + config()?.scope?.exclude : ""}</Text>
          <If when={enabled()}>
            <View class="flex-row items-center gap-2">
              <Input testID="sync-rename" value={name()} placeholder="Local device name" accessibilityLabel="Local device name"
                onChange={({ value }) => name.set(value)} class={field} />
              <SyncButton id="sync-rename-save" label="Rename" disabled={pending() || name().trim() === config()?.name}
                press={() => update({ name: name().trim() })} />
            </View>
            <Option title="Upload local saves automatically" checked={!!config()?.upload} change={(upload) => update({ upload })} />
            <Option title="Apply remote changes automatically" checked={!!config()?.refresh} change={(refresh) => update({ refresh })} />
            <Text class={hint}>Sync Now runs both directions once. Unsaved edits wait for a successful save.</Text>
          </If>
          <View class="flex-row items-center gap-2">
            <If when={enabled()}>
              <SyncButton id="settings-sync-now" label="Sync Now" primary disabled={sync.running()} press={() => void sync.run(true)} />
            </If>
            <SyncButton id="sync-toggle" label={enabled() ? "Disable Sync" : "Resume Sync"}
              disabled={pending()} press={() => update({ enabled: !enabled() })} />
          </View>
        </View>
      </If>
      <If when={!enabled()}>
        <View class="gap-2 rounded-md border border-border bg-card p-3">
          <Text class={label}>{config() ? "Reconnect with a new scope or workspace" : "Local folder"}</Text>
          <View class="flex-row items-center gap-2">
            <Input testID="sync-root" accessibilityLabel="Local folder" value={root()} placeholder="Choose an existing folder"
              onChange={({ value }) => { invalidate(); root.set(value); }} class={field} />
            <SyncButton id="sync-browse" label="Browse…" disabled={pending()} press={() => void run(async () => {
              const dir = await NativeDialogs.chooseSyncFolder();
              if (dir) { invalidate(); root.set(dir); }
            })} />
          </View>
          <Option id="sync-extras" title="Include external files and attachments" checked={extras()} change={v => { invalidate(); extras.set(v); }} />
          <If when={extras()}>
            <Text class={hint}>Includes .leojs, Markdown, text, source code, images, PDF and other supported files, even when no outline references them. Review the list below.</Text>
          </If>
          <Text class={label}>Exclude files or folders · relative paths separated by commas</Text>
          <View class="flex-row">
            <Input testID="sync-exclude" value={exclude()} placeholder="exports/, private/notes.md" accessibilityLabel="Excluded paths"
              onChange={({ value }) => { invalidate(); exclude.set(value); }} class={field} />
          </View>
          <Text class={label}>Server address</Text>
          <View class="flex-row">
            <Input testID="sync-server" value={server()} placeholder="https://sync.example.com or http://100.64.0.1:7816" accessibilityLabel="Server address"
              onChange={({ value }) => { invalidate(); server.set(value); }} class={field} />
          </View>
          <Text class={label}>Device token</Text>
          <View class="flex-row">
            <Input testID="sync-token" masked value={token()} placeholder="Token from leo-nsh-sync register" accessibilityLabel="Device token"
              onChange={({ value }) => { invalidate(); token.set(value); }} class={field} />
          </View>
          <Text class={label}>Device name on this computer</Text>
          <View class="flex-row">
            <Input testID="sync-name" value={name()} placeholder="Optional" accessibilityLabel="Device name"
              onChange={({ value }) => name.set(value)} class={field} />
          </View>
          <View class="flex-row items-center gap-2">
            <SyncButton id="sync-test" label="Test Connection" disabled={pending() || !credentials()} press={() => void run(() => setup("test"))} />
            <SyncButton id="sync-preview" label="Preview" disabled={pending() || !credentials() || !root().trim()} press={() => void run(() => setup("preview"))} />
            <SyncButton id="sync-enable" label="Save & Enable" primary disabled={pending() || !plan()?.identity} press={() => void run(() => setup("enable"))} />
          </View>
          <Text class={hint}>Test checks this device only. Preview compares names and versions before any transfer.</Text>
          <If when={!!note()}><Text class={hint}>{note()}</Text></If>
          <If when={!!plan()}>
            <Text class={label}>First sync · {Object.keys(plan()?.files ?? {}).length} files</Text>
            <Each of={Object.entries(plan()?.files ?? {})}>{(row) =>
              <Text class={hint}>{row()[0]} · {row()[1]}</Text>
            }</Each>
          </If>
        </View>
      </If>
      <If when={pending()}><Text class={hint}>Working…</Text></If>
      <If when={!!failure() || !!sync.error()}><Text class="text-xs text-destructive">{failure() || sync.error()}</Text></If>
    </View>
  );
}
