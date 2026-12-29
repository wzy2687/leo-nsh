import { cleanup, computed } from "nsh";
import { Application, Window, type WindowRef } from "nsh/desktop";
import { installAppMenu } from "./appMenu";
import { installSettings } from "./settings";
import { displayName, store } from "./store";
import { Workbench } from "./views/Workbench";

export function App() {
  installSettings();
  store.followSettings();
  installAppMenu();
  cleanup(() => store.stopAISession());
  cleanup(() => store.stopAutoSaves());
  cleanup(() => store.workspaceSync.close());
  const title = computed(() => {
    const path = store.fileName();
    const name = path ? displayName(path) : "LeoNSH";
    const dirty = store.changed() ? " •" : "";
    return `${name}${dirty} — LeoNSH`;
  });

  // Both Quit (including logout) and the close button flush pending saves.
  let main: WindowRef | undefined;
  cleanup(
    Application.on("quitRequest", async () => {
      if (await store.confirmLeaving()) Application.quit();
      else Application.cancelQuitRequest();
    }),
  );
  Application.setQuitRequestOptions({ system: true });

  return (
    <Window
      ref={main}
      id="main"
      title={title()}
      closeOnPress={false}
      onClosePress={async () => {
        if (await store.confirmLeaving()) main?.close();
      }}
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
