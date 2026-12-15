import { type ImageAsset, Text } from "nsh";
import { Button, Tooltip } from "nsh/base";
import { Icon } from "./Icon";

/** Compact 28x28 toolbar icon button with tooltip and shortcut hint. */
export function IconButton(props: {
  icon: ImageAsset;
  label: string;
  shortcut?: string;
  disabled?: boolean;
  testID?: string;
  onPress: () => void;
}) {
  return (
    <Button
      testID={props.testID}
      onPress={props.onPress}
      disabled={props.disabled}
      accessibilityLabel={props.label}
      class="h-7 w-7 items-center justify-center rounded-md transition-colors hover:bg-accent active:bg-accent/60 disabled:opacity-35 focus-visible:outline-2 focus-visible:outline-ring"
      tooltip={
        <Tooltip placement="bottom" class="flex-row gap-2 rounded-md border border-border bg-popover px-2 py-1 shadow-md">
          <Text class="text-xs text-popover-foreground">{props.label}</Text>
          <If when={!!props.shortcut}>
            <Text class="text-xs text-muted-foreground">{props.shortcut}</Text>
          </If>
        </Tooltip>
      }
    >
      <Icon src={props.icon} />
    </Button>
  );
}
