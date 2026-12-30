import { signal, Storage } from "nsh";
import type { LeoStore } from "./store";

// Local desktop preference only. Never read sync policy from an outline or
// include it in the personal settings export. The native binding owns the key.
const KEY = "leonsh:workspace-sync-v1";
type Identity = { device_id: string; workspace_id: string };
type Config = {
  id: string; root: string; server: string; identity: Identity; name: string;
  enabled: boolean; upload: boolean; refresh: boolean;
  scope?: { extras: boolean; exclude: string };
};
type History = {
  path: string; head: number; selected: number | null;
  versions: { revision: number; device_id: string; created_at: number; size: number; digest: string | null }[];
  members: { path: string; revision: number; current: number; deleted: boolean; diff: string }[];
};
export type SyncLimits = { max_file_mib: number; max_group_mib: number };
type Status = { pending: string[]; problems: Record<string, string>; limits?: SyncLimits };
export type ReviewField = {
  gnx: string; label: string; position?: string; field: string;
  base: string | null; local: string | null; remote: string | null;
};
export type Review = {
  path: string; revision: number; base_revision: number | null; local_digest: string | null;
  device: string; local_device: string; deleted: boolean; whole: boolean; reason: unknown; fields: ReviewField[];
};
type Reply = {
  limits?: SyncLimits;
  history?: History;
  error?: string; ready?: boolean; status?: Status; versions?: Record<string, number>;
  waiting?: Record<string, string>; changed?: number[]; cursor?: number;
  id?: string; identity?: Identity; files?: Record<string, string>; review?: Review;
};

export class WorkspaceSync {
  readonly config = signal<Config | null>(null);
  readonly status = signal<Status>({ pending: [], problems: {} });
  readonly versions = signal<Record<string, number>>({});
  readonly waiting = signal<Record<string, string>>({});
  readonly running = signal(false);
  readonly error = signal("");
  readonly last = signal("");
  readonly review = signal<Review | null>(null);
  readonly history = signal<History | null>(null);
  readonly reviewError = signal("");
  private timer?: ReturnType<typeof setTimeout>;
  private generation = 0;
  private queued = false;
  private closed = false;

  constructor(private store: LeoStore) {}

  async restore() {
    try {
      const raw = await Storage.getItem(KEY);
      if (!raw || this.closed || this.config()) return;
      const data = JSON.parse(raw) as Config;
      if (!data.id || !data.root || !data.server || !data.identity?.device_id) return;
      this.config.set(data);
      if (data.enabled === true) this.schedule(100);
    } catch {
      this.error.set("Could not read this device's sync settings.");
    }
  }

  async request(input: { action: string; [key: string]: unknown }): Promise<Reply> {
    // A recent keystroke may delay applying a download, but never delay
    // uploading an already saved snapshot until the next heartbeat.
    const raw = await this.store.engine.workspaceSync(JSON.stringify(input), this.store.syncBusy(false));
    return JSON.parse(raw);
  }

  async configure(config: Config) {
    // Persist opt-in before starting any transfers. Ignore late responses from
    // a stopped binding, even when the next one uses the same directory.
    await Storage.setItem(KEY, JSON.stringify(config));
    this.store.engine.cancelWorkspaceSync();
    this.cancel();
    if (this.config()?.id !== config.id) {
      this.last.set("");
      this.status.set({ pending: [], problems: {} });
      this.versions.set({});
      this.waiting.set({});
    }
    this.config.set(config);
    this.history.set(null);
    this.error.set("");
    this.review.set(null);
    if (config.enabled) this.schedule(0);
  }

  private cancel() {
    ++this.generation;
    if (this.timer !== undefined) clearTimeout(this.timer);
    this.queued = false;
  }

  close() {
    if (this.closed) return;
    this.store.engine.cancelWorkspaceSync();
    this.closed = true;
    this.cancel();
  }

  saved() {
    if (this.config()?.enabled && !this.closed) this.schedule(120);
  }

  private schedule(ms: number) {
    if (this.timer !== undefined) clearTimeout(this.timer);
    if (this.closed || !this.config()?.enabled) return;
    this.timer = setTimeout(() => void this.run(), ms);
  }

  private async listen(id: string, cursor: number, generation: number) {
    // SSE wakes a pass immediately. Heartbeats also cover external disk edits.
    const reply = await this.request({ action: "wait", id, cursor }).catch(() => ({ error: "offline" }));
    if (generation === this.generation) this.schedule(reply.error ? 5000 : 50);
  }

  private finish(reply: Reply, gen: number, explicitResult = false) {
    if (reply.ready) {
      const accept = gen === this.generation && !this.closed && !!this.config()?.enabled;
      reply = JSON.parse(this.store.engine.finishWorkspaceSync(accept, this.store.syncBusy(!explicitResult))) as Reply;
    }
    if (gen !== this.generation) return;
    if (reply.status) this.status.set(reply.status);
    if (reply.error) throw new Error(reply.error);
    if (reply.waiting) this.waiting.set(reply.waiting);
    if (reply.versions) this.versions.set(reply.versions);
    if (reply.changed?.length) this.store.refreshAfterSync(reply.changed);
    return reply;
  }

  async run(manual = false) {
    const config = this.config();
    if (!config?.enabled || this.closed) return;
    if (this.running()) { this.queued = true; return; }
    this.cancel();
    const gen = this.generation;
    this.running.set(true);
    let cursor: number | undefined;
    try {
      const reply = await this.request({
        action: "sync", id: config.id, upload: manual || config.upload, refresh: manual || config.refresh,
      });
      const result = this.finish(reply, gen);
      if (!result) return;
      this.error.set("");
      this.last.set(new Date().toLocaleTimeString());
      cursor = result.cursor;
    } catch (e) {
      if (gen === this.generation) this.error.set(String(e));
    } finally {
      this.running.set(false);
      if (this.queued) this.schedule(120);
      else if (gen === this.generation) {
        if (cursor === undefined) this.schedule(5000);
        else void this.listen(config.id, cursor, gen);
      }
    }
  }

  async showHistory(path: string, revision?: number) {
    const c = this.config();
    if (!c?.enabled || this.running()) return;
    this.running.set(true);
    this.reviewError.set("");
    try {
      const reply = await this.request({ action: "history", id: c.id, path, revision });
      if (reply.error || !reply.history) throw new Error(reply.error ?? "Could not load history");
      if (this.config() === c && (!revision || this.history()?.path === path)) this.history.set(reply.history);
    } catch (e) {
      this.reviewError.set(String(e));
    } finally {
      this.running.set(false);
      if (this.queued) this.schedule(120);
    }
  }

  async restoreVersion() {
    const c = this.config(), h = this.history();
    if (!c?.enabled || !h?.selected || this.running()) return;
    this.cancel();
    const gen = this.generation;
    this.running.set(true);
    this.reviewError.set("");
    try {
      const result = this.finish(await this.request({
        action: "restore", id: c.id, path: h.path, revision: h.selected, expected: h.head,
      }), gen, true);
      if (!result) return;
      if (result.status?.problems[h.path]) throw new Error(result.status.problems[h.path]);
      this.history.set(null);
    } catch (e) {
      this.reviewError.set(String(e));
    } finally {
      this.running.set(false);
      this.schedule(200);
    }
  }

  async compare(path: string) {
    const c = this.config();
    if (!c?.enabled || this.running()) return;
    this.running.set(true);
    this.reviewError.set("");
    try {
      const reply = await this.request({ action: "review", id: c.id, path });
      if (reply.error || !reply.review) throw new Error(reply.error ?? "Could not compare");
      if (this.config() === c) this.review.set(reply.review);
    } catch (e) {
      this.reviewError.set(String(e));
    } finally {
      this.running.set(false);
      if (this.queued) this.schedule(120);
    }
  }

  async resolve(action: string, texts: string[]) {
    const doc = this.review(), c = this.config();
    if (!c?.enabled || !doc || this.running()) return;
    this.cancel();
    const gen = this.generation;
    this.running.set(true);
    this.reviewError.set("");
    try {
      const choice = {
        action, revision: doc.revision, base_revision: doc.base_revision, local_digest: doc.local_digest,
        fields: doc.fields.map((v, i) => [v.gnx, v.field, texts[i]]), text: texts[0],
      };
      const result = this.finish(await this.request({ action: "resolve", id: c.id, path: doc.path, choice }), gen, true);
      if (!result) return;
      if (result.status?.problems[doc.path]) throw new Error(result.status.problems[doc.path]);
      this.review.set(null);
    } catch (e) {
      this.reviewError.set(String(e));
    } finally {
      this.running.set(false);
      this.schedule(200);
    }
  }
}
