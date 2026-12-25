import { computed, openUrl, Scroll, signal, Text, View } from "nsh";
import { Button, Editor } from "nsh/base";
import close from "../../assets/icons/close.svg";
import { editorFontFamily } from "../settings";
import { store } from "../store";
import { IconButton } from "../ui/IconButton";

interface RenderBlock {
  kind: "h1" | "h2" | "h3" | "h4" | "code" | "quote" | "bullet" | "hr" | "link" | "p";
  text: string;
}

function parseMarkdownBlocks(source: string): RenderBlock[] {
  const lines = source.split("\n");
  const blocks: RenderBlock[] = [];
  let inCode = false;
  let codeBuf: string[] = [];

  for (const raw of lines) {
    const trimmed = raw.trim();
    if (trimmed.startsWith("```") || trimmed.startsWith("~~~")) {
      if (inCode) {
        blocks.push({ kind: "code", text: codeBuf.join("\n") });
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
      blocks.push({ kind: "hr", text: "" });
    } else if (/^#{1,6}\s+/.test(trimmed)) {
      const m = trimmed.match(/^(#{1,6})\s+(.*)$/)!;
      const level = m[1].length;
      const kind = level === 1 ? "h1" : level === 2 ? "h2" : level === 3 ? "h3" : "h4";
      blocks.push({ kind, text: m[2].trim() });
    } else if (trimmed.startsWith("> ")) {
      blocks.push({ kind: "quote", text: trimmed.slice(2).trim() });
    } else if (trimmed.startsWith("- ") || trimmed.startsWith("* ")) {
      blocks.push({ kind: "bullet", text: trimmed.slice(2).trim() });
    } else if (/^https?:\/\/\S+$/i.test(trimmed)) {
      blocks.push({ kind: "link", text: trimmed });
    } else {
      blocks.push({ kind: "p", text: trimmed });
    }
  }
  if (codeBuf.length > 0) {
    blocks.push({ kind: "code", text: codeBuf.join("\n") });
  }
  return blocks;
}

/** Dual-mode preview pane: Rendered Markdown document view (`viewrendered`) or Composed `@others`/`<< section >>` code view. */
export function PreviewView() {
  const mode = signal<"rendered" | "composed">("rendered");
  // The active node, its body and its referenced sections can all change on a workspace refresh.
  const composed = computed(() => store.state().selectedGnx ? store.engine.composeScript("") : "");
  const blocks = computed(() => parseMarkdownBlocks(composed()));

  return (
    <View testID="preview-pane" accessibilityLabel="Preview" class="flex-1 bg-background">
      <View class="h-8 flex-row items-center gap-1 border-b border-border bg-muted/20 px-1">
        <Button
          testID="btn-preview-rendered"
          selected={mode() === "rendered"}
          onPress={() => mode.set("rendered")}
          class="h-6 rounded px-1.5 text-xs text-muted-foreground hover:bg-accent selected:bg-accent selected:text-foreground"
        >
          Rendered
        </Button>
        <Button
          testID="btn-preview-composed"
          selected={mode() === "composed"}
          onPress={() => mode.set("composed")}
          class="h-6 rounded px-1.5 text-xs text-muted-foreground hover:bg-accent selected:bg-accent selected:text-foreground"
        >
          Composed Code
        </Button>
        <View class="flex-1" />
        <IconButton testID="btn-close-preview" icon={close} label="Close preview" onPress={() => store.previewOpen.set(false)} />
      </View>

      {mode() === "composed" ? (
        <Editor
          testID="preview-code"
          class="flex-1"
          readOnly
          value={composed()}
          language={store.bodyLanguage()}
          fontFamily={editorFontFamily()}
          lineNumbers
          classes={{ gutter: "border-r border-border bg-muted pl-2 pr-2", content: "pl-2" }}
        />
      ) : (
        <Scroll class="flex-1 bg-background" contentClass="gap-2 p-3">
          <If when={blocks().length === 0}>
            <Text class="text-xs text-muted-foreground">Empty node</Text>
          </If>
          <Each of={blocks()} key={(block, index) => `${index}:${block.kind}`}>
            {(b) => {
              const kind = b().kind;
              if (kind === "h1") {
                return <Text class="text-base font-bold text-foreground">{b().text}</Text>;
              }
              if (kind === "h2") {
                return <Text class="text-sm font-semibold text-foreground">{b().text}</Text>;
              }
              if (kind === "h3") {
                return <Text class="text-xs font-semibold text-foreground">{b().text}</Text>;
              }
              if (kind === "h4") {
                return <Text class="text-xs font-medium text-muted-foreground">{b().text}</Text>;
              }
              if (kind === "hr") {
                return <View class="my-1 h-px bg-border" />;
              }
              if (kind === "quote") {
                return (
                  <View class="border-l-2 border-primary pl-2">
                    <Text class="text-xs text-muted-foreground">{b().text}</Text>
                  </View>
                );
              }
              if (kind === "bullet") {
                return (
                  <View class="flex-row gap-1.5 pl-1">
                    <Text class="text-xs text-muted-foreground">•</Text>
                    <Text class="flex-1 text-xs text-foreground">{b().text}</Text>
                  </View>
                );
              }
              if (kind === "code") {
                return (
                  <View class="rounded-md border border-border bg-muted/60 p-2">
                    <Text class="font-mono text-xs text-foreground">{b().text}</Text>
                  </View>
                );
              }
              if (kind === "link") {
                return (
                  <Button onPress={() => void openUrl(b().text)} class="self-start">
                    <Text class="text-xs text-primary">{b().text}</Text>
                  </Button>
                );
              }
              return <Text class="text-xs text-foreground">{b().text}</Text>;
            }}
          </Each>
        </Scroll>
      )}
    </View>
  );
}
