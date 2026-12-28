import { Clipboard, Scroll, signal, Text, View } from "nsh";
import { Button } from "nsh/base";
import { Window } from "nsh/desktop";
import { store } from "../store";

function Setup() {
  const guide = store.engine.aiSetupGuide();
  const offline = signal(false);
  const prompt = () => `请阅读本机的 LeoNSH 接入说明文件：\n${guide}\n按说明为当前 AI 助手安装或更新 LeoNSH Skill。` +
    (offline()
      ? "我只需要离线新建大纲。只运行 guide 确认支持 create，不要启动或连接 LeoNSH，也不要创建或修改大纲。"
      : "运行 guide 和 context 验证连接。只报告大纲名称和当前选中的节点，不要修改或保存大纲。");
  const note = signal("");
  const copying = signal(false);
  const failed = () => store.aiAutomatic() && !store.aiConnected() && store.state().activeFileId !== null;
  function status() {
    if (!store.aiAutomatic()) return store.aiConnected() ? "This outline only" : "Off";
    if (store.aiConnected()) return "On";
    return failed() ? "Unavailable" : "Waiting for an outline";
  }

  async function copyPrompt(offlineOnly = false) {
    if (!guide || copying()) return;
    offline.set(offlineOnly);
    copying.set(true);
    note.set("");
    try {
      const result = await Clipboard.writeText(prompt());
      if (result === "failed") throw new Error("Clipboard unavailable");
      note.set(result === "written" ? "Copied. Paste the prompt into your AI assistant." : "Paste the prompt into your AI assistant.");
    } catch {
      note.set("Could not copy. Select the prompt above and copy it manually.");
    } finally {
      copying.set(false);
    }
  }

  return (
    <View class="flex-1 bg-background">
      <Scroll class="flex-1" contentClass="gap-4 p-5">
        <View class="gap-1.5">
          <View class="flex-row items-center gap-2">
            <Text role="header" class="flex-1 text-base font-semibold text-foreground">Automatic AI access</Text>
            <View class="h-2 w-2 rounded-full" classList={{ "bg-primary": store.aiConnected(), "bg-muted-foreground": !store.aiConnected() }} />
            <Text testID="ai-access-state" class="text-xs text-muted-foreground">
              {status()}
            </Text>
          </View>
          <Text class="text-sm text-muted-foreground">
            Local tools under your account can read and edit the active outline, including unsaved changes. Edits to existing files auto-save after 5 seconds or on close and can trigger trusted hooks and external writes. Access follows the active tab and resumes after restart. Choose Disconnect AI in the status bar to turn it off.
          </Text>
        </View>
        <View class="gap-2">
          <Text role="header" class="text-sm font-medium text-foreground">Install the LeoNSH Skill</Text>
          <Text class="text-sm text-muted-foreground">Paste this prompt into your local AI assistant once. If you move LeoNSH, copy it again to update the path.</Text>
          <If when={!!guide}>
            <View selectable class="rounded-md border border-border bg-muted/40 px-3 py-2.5">
              <Text testID="ai-setup-prompt" class="text-sm text-foreground">{prompt()}</Text>
            </View>
            <If when={!store.aiAutomatic() && !store.aiConnected()}>
              <View class="flex-row items-center gap-2">
                <Text class="flex-1 text-xs text-muted-foreground">Create new files without sharing an open outline</Text>
                <Button testID="ai-copy-offline" disabled={copying()} onPress={() => void copyPrompt(true)}
                  class="rounded px-2 py-1 hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring">
                  <Text class="text-xs font-medium text-primary">Copy Offline Prompt</Text>
                </Button>
              </View>
            </If>
          </If>
          <If when={!guide}>
            <Text class="text-sm text-destructive">Could not find ai-read.md. Check the LeoNSH installation.</Text>
          </If>
          <If when={!!note()}><Text class="text-xs text-foreground">{note()}</Text></If>
          <If when={failed()}><Text class="text-xs text-destructive">Could not connect. Check the Log and try again.</Text></If>
          <If when={!!store.aiStorageError()}><Text class="text-xs text-destructive">{store.aiStorageError()}</Text></If>
        </View>
      </Scroll>
      <View class="flex-row items-center gap-2 border-t border-border px-5 py-3">
        <Button
          testID="ai-toggle-access"
          onPress={() => {
            note.set("");
            offline.set(false);
            if (store.aiAutomatic()) store.disconnectAI();
            else store.enableAutomaticAI();
          }}
          class="h-8 items-center justify-center rounded-md border border-border px-3 hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring"
        >
          <Text class="text-sm text-foreground">{store.aiAutomatic() ? "Disconnect AI" : "Enable Only"}</Text>
        </Button>
        <View class="flex-1" />
        <Button
          testID="ai-copy-prompt"
          disabled={!guide || copying()}
          onPress={() => {
            if (!store.aiAutomatic() || failed()) store.enableAutomaticAI();
            void copyPrompt();
          }}
          class="h-8 items-center justify-center rounded-md bg-primary px-3 hover:opacity-90 disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-ring"
        >
          <Text class="text-sm font-medium text-primary-foreground">{store.aiAutomatic() ? "Copy Prompt" : "Enable & Copy Prompt"}</Text>
        </Button>
      </View>
    </View>
  );
}

export function ConnectAIWindow() {
  return (
    <Window
      id="ai-setup"
      title="Connect AI"
      parent="main"
      open={store.aiSetupOpen()}
      onOpenChange={({ open }) => store.aiSetupOpen.set(open)}
      defaultSize={{ width: 560, height: 466 }}
      minSize={{ width: 400, height: 280 }}
      minimizable={false}
      maximizable={false}
      closeOnEscape
    >
      <If when={store.aiSetupOpen()}><Setup /></If>
    </Window>
  );
}
