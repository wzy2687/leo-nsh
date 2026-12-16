import { computed, openUrl, Scroll, signal, Text, View } from "nsh";
import { Button, Editor } from "nsh/base";
import { store } from "../store";

type RenderBlock =
  | { id: string; kind: "h1" | "h2" | "h3" | "h4"; text: string }
  | { id: string; kind: "code"; text: string }
  | { id: string; kind: "quote"; text: string }
  | { id: string; kind: "bullet"; text: string }
  | { id: string; kind: "hr" }
  | { id: string; kind: "link"; url: string }
  | { id: string; kind: "p"; text: string };

function parseMarkdownBlocks(source: string): RenderBlock[] {
  const lines = source.split("\n");
  const blocks: RenderBlock[] = [];
  let inCode = false;
  let codeBuf: string[] = [];
  let seq = 0;

  for (const raw of lines) {
    const trimmed = raw.trim();
    if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) {
      if (inCode) {
        blocks.push({ id: `b${seq++}`, kind: "code", text: codeBuf.join("\n") });
        codeBuf = [];
        inCode = false;
      } else {
        inCode = true;
      }
      continue;
    }
    if (inCode) {
      codeBuf.push(raw);
      continue;
    }
    if (!trimmed) continue;
    if (trimmed === "---" || trimmed === "***" || trimmed === "___") {
      blocks.push({ id: `b${seq++}`, kind: "hr" });
    } else if (/^#{1,6}\s+/.test(trimmed)) {
      const m = trimmed.match(/^(#{1,6})\s+(.*)$/)!;
      const level = m[1].length;
      const kind = level === 1 ? "h1" : level === 2 ? "h2" : level === 3 ? "h3" : "h4";
      blocks.push({ id: `b${seq++}`, kind, text: m[2].trim() });
    } else if (trimmed.startsWith("> ")) {
      blocks.push({ id: `b${seq++}`, kind: "quote", text: trimmed.slice(2).trim() });
    } else if (trimmed.startsWith("- ") || trimmed.startsWith("* ")) {
      blocks.push({ id: `b${seq++}`, kind: "bullet", text: trimmed.slice(2).trim() });
    } else if (/^https?:\/\/\S+$/i.test(trimmed)) {
      blocks.push({ id: `b${seq++}`, kind: "link", url: trimmed });
    } else {
      blocks.push({ id: `b${seq++}`, kind: "p", text: trimmed });
    }
  }
  if (codeBuf.length > 0) {
    blocks.push({ id: `b${seq++}`, kind: "code", text: codeBuf.join("\n") });
  }
  return blocks;
}

/** Dual-mode preview pane: Rendered Markdown document view (`viewrendered`) or Composed `@others`/`<< section >>` code view. */
export function PreviewView() {
  const mode = signal<"rendered" | "composed">("rendered");
  const blocks = computed(() => parseMarkdownBlocks(store.composedPreview()));

  return (
    <View class="flex-1">
      <View class="h-7 flex-row items-center gap-1 border-b border-border bg-muted/20 px-2">
        <Button
          testID="btn-preview-rendered"
          selected={mode() === "rendered"}
          onPress={() => mode.set("rendered")}
          class="h-5 rounded px-2 text-xs text-muted-foreground hover:bg-accent selected:bg-accent selected:text-foreground"
        >
          Rendered
        </Button>
        <Button
          testID="btn-preview-composed"
          selected={mode() === "composed"}
          onPress={() => mode.set("composed")}
          class="h-5 rounded px-2 text-xs text-muted-foreground hover:bg-accent selected:bg-accent selected:text-foreground"
        >
          Composed Code
        </Button>
      </View>

      {mode() === "composed" ? (
        <Editor
          class="flex-1"
          readOnly
          value={store.composedPreview()}
          language={store.bodyLanguage()}
          lineNumbers
          classes={{ gutter: "border-r border-border bg-muted pl-2 pr-2", content: "pl-2" }}
        />
      ) : (
        <Scroll class="flex-1 bg-background" contentClass="gap-2 p-3">
          <If when={blocks().length === 0}>
            <Text class="text-xs text-muted-foreground">Empty node</Text>
          </If>
          <Each of={blocks()} key={(b) => b.id}>
            {(b) => {
              const item = b();
              if (item.kind === "h1") {
                return <Text class="text-base font-bold text-foreground">{item.text}</Text>;
              }
              if (item.kind === "h2") {
                return <Text class="text-sm font-semibold text-foreground">{item.text}</Text>;
              }
              if (item.kind === "h3") {
                return <Text class="text-xs font-semibold text-foreground">{item.text}</Text>;
              }
              if (item.kind === "h4") {
                return <Text class="text-xs font-medium text-muted-foreground">{item.text}</Text>;
              }
              if (item.kind === "hr") {
                return <View class="my-1 h-px bg-border" />;
              }
              if (item.kind === "quote") {
                return (
                  <View class="border-l-2 border-primary pl-2">
                    <Text class="text-xs text-muted-foreground">{item.text}</Text>
                  </View>
                );
              }
              if (item.kind === "bullet") {
                return (
                  <View class="flex-row gap-1.5 pl-1">
                    <Text class="text-xs text-muted-foreground">•</Text>
                    <Text class="flex-1 text-xs text-foreground">{item.text}</Text>
                  </View>
                );
              }
              if (item.kind === "code") {
                return (
                  <View class="rounded-md border border-border bg-muted/60 p-2">
                    <Text class="font-mono text-xs text-foreground">{item.text}</Text>
                  </View>
                );
              }
              if (item.kind === "link") {
                return (
                  <Button onPress={() => void openUrl(item.url)} class="self-start">
                    <Text class="text-xs text-primary">{item.url}</Text>
                  </Button>
                );
              }
              return <Text class="text-xs text-foreground">{item.text}</Text>;
            }}
          </Each>
        </Scroll>
      )}
    </View>
  );
}
