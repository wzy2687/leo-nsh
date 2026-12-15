import { Text, View } from "nsh";
import { Button, Tooltip } from "nsh/base";
import { Menu, type MenuItem } from "nsh/desktop";
import plus from "../../assets/icons/plus.svg";
import { MAKE_BUTTON, store } from "../store";
import type { ButtonChoiceDto, ScriptButtonDto } from "../types";
import { Icon } from "../ui/Icon";

function choiceLabel(name: string) {
  return name.replace(/^@rclick\s*/, "").trim() || name;
}

function choiceItems(button: ScriptButtonDto, choices: ButtonChoiceDto[]): MenuItem[] {
  return choices.map((choice) =>
    choice.children.length > 0
      ? { label: choiceLabel(choice.name), submenu: choiceItems(button, choice.children) }
      : { label: choiceLabel(choice.name), onSelect: () => store.clickScriptButton(button, choice.gnx) },
  );
}

function showButtonMenu(button: ScriptButtonDto, at: { x: number; y: number }) {
  const own = choiceItems(button, button.rclicks);
  const made = button.name !== MAKE_BUTTON;
  Menu.popup(
    [
      ...own,
      ...(own.length > 0 ? [{ type: "separator" as const }] : []),
      { label: "Run", onSelect: () => store.clickScriptButton(button) },
      { label: "Go to Script", disabled: !made, onSelect: () => store.goToButtonScript(button) },
      { type: "separator" as const },
      { label: "Remove Button", disabled: !made, onSelect: () => store.removeButton(button) },
    ],
    at,
  );
}

function ScriptButtonView(props: { button: ScriptButtonDto }) {
  const makes = () => props.button.name === MAKE_BUTTON;
  const selected = () => store.selectedNode()?.label ?? "";
  return (
    <Button
      onPress={() => store.clickScriptButton(props.button)}
      onContextMenu={(event) => showButtonMenu(props.button, event.pagePosition)}
      disabled={makes() && !store.selectedNode()}
      accessibilityLabel={makes() ? "Make a script button from the selected node" : `Script button ${props.button.name}`}
      class="h-6 flex-row items-center gap-1 rounded-md border border-border bg-background px-2 transition-colors hover:bg-accent active:bg-accent/60 disabled:opacity-35 focus-visible:outline-2 focus-visible:outline-ring"
      classList={{ "border-dashed": makes() }}
      tooltip={
        <Tooltip placement="bottom" class="max-w-96 rounded-md border border-border bg-popover px-2 py-1 shadow-md">
          <Text class="text-xs text-popover-foreground">
            {makes() ? `Make a button that runs “${selected()}”` : `Run the script of “${props.button.name}”`}
          </Text>
        </Tooltip>
      }
    >
      <If when={makes()}>
        <Icon src={plus} size={12} tone="muted" />
      </If>
      <Text style={{ numberOfLines: 1 }} class="max-w-48 text-xs text-foreground">
        {props.button.name}
      </Text>
    </Button>
  );
}

export function ScriptButtons() {
  return (
    <If when={store.files().length > 0 && store.scriptButtons().length > 0}>
      <View accessibilityLabel="Script buttons" role="toolbar" class="min-h-8 flex-row flex-wrap items-center gap-1 border-b border-border bg-muted/40 px-2 py-1">
        <Each of={store.scriptButtons()} key={(button) => `${button.index}-${button.gnx}`}>
          {(button) => <ScriptButtonView button={button()} />}
        </Each>
      </View>
    </If>
  );
}
