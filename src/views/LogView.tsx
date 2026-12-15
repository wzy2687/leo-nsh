import { effect, List, type ListRef, Text } from "nsh";
import { store } from "../store";

export function LogView() {
  let list: ListRef | undefined;
  effect(() => {
    store.logLines();
    requestAnimationFrame(() => list?.scrollToEnd({ animated: false }));
  });
  return (
    <List
      ref={list}
      each={store.logLines()}
      keyExtractor={(line) => String(line.id)}
      estimatedItemSize={18}
      accessibilityLabel="Log"
      class="flex-1"
    >
      {(line) => (
        <Text
          class="px-3 font-mono text-xs"
          classList={{
            "text-foreground": line().kind === "log",
            "text-muted-foreground": line().kind === "info",
            "text-destructive": line().kind === "error",
          }}
        >
          {line().text}
        </Text>
      )}
    </List>
  );
}
