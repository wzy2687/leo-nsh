import { computed, openUrl, Scroll, signal, Text, View } from "nsh";
import { Button, Editor, TextView } from "nsh/base";
import close from "../../assets/icons/close.svg";
import { editorFontFamily } from "../settings";
import { store } from "../store";
import { IconButton } from "../ui/IconButton";

/** Dual-mode preview pane: Rendered Markdown document view (`viewrendered`) or Composed `@others`/`<< section >>` code view. */
export function PreviewView() {
  const mode = signal<"rendered" | "composed">("rendered");
  // The active node, its body and its referenced sections can all change on a workspace refresh.
  const composed = computed(() => store.state().selectedGnx ? store.engine.composeScript("") : "");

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
        <Scroll class="flex-1 bg-background" contentClass="p-3">
          {composed().trim() ? (
            <TextView
              markdown={composed()}
              options={{ preserveLineBreaks: true, html: false, images: false, math: false }}
              selectable
              onLinkPress={({ url }) => {
                if (/^https?:\/\//i.test(url)) void openUrl(url);
              }}
              classes={{
                root: "gap-2 text-xs text-foreground",
                heading1: "text-base font-bold",
                heading2: "text-sm font-semibold",
                heading3: "text-xs font-semibold",
                tableGrid: "border-border",
                tableCell: "border-border px-2 py-1",
                tableHeaderCell: "bg-muted font-semibold",
              }}
            />
          ) : (
            <Text class="text-xs text-muted-foreground">Empty node</Text>
          )}
        </Scroll>
      )}
    </View>
  );
}
