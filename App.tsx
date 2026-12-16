import { computed, mount } from "nsh";
import { Window } from "nsh/desktop";
import { installAppMenu } from "./src/appMenu";
import { installSettings } from "./src/settings";
import { displayName, store } from "./src/store";
import { Workbench } from "./src/views/Workbench";

export function App() {
  installSettings();
  store.followSettings();
  installAppMenu();
  const title = computed(() => {
    const path = store.fileName();
    const name = path ? displayName(path) : "LeoNSH";
    const dirty = store.changed() ? " •" : "";
    return `${name}${dirty} — LeoNSH`;
  });

  return (
    <Window
      id="main"
      title={title()}
      defaultSize={{ width: 1200, height: 800 }}
      minSize={{ width: 760, height: 500 }}
      restoreBounds
      onFocusChange={({ focused }) => {
        if (focused) void store.checkExternalChanges("focus");
      }}
    >
      <Workbench />
    </Window>
  );
}

mount(App);
