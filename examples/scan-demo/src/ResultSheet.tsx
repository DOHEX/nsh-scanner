import { Clipboard, openUrl, signal, Text, View } from "nsh";
import type { DetectedBarcode } from "nsh-scanner";
import { codeKey, formatNames, isWebUrl, symbolIcon } from "./scan";
import { Button, Icon, Sheet, toast } from "./ui";

const COPIED_HOLD = 2000;

export function ResultSheet(props: {
  open: boolean;
  codes: DetectedBarcode[];
  onDismiss: () => void;
  onScanAgain: () => void;
}) {
  const copied = signal<string | null>(null);
  let resetCopied: number | undefined;

  const copy = async (code: DetectedBarcode) => {
    try {
      await Clipboard.writeText(code.rawValue);
    } catch {
      toast("Couldn’t copy", "failed");
      return;
    }
    copied.set(codeKey(code));
    toast("Copied");
    clearTimeout(resetCopied);
    resetCopied = setTimeout(() => copied.set(null), COPIED_HOLD);
  };

  const open = (code: DetectedBarcode) => {
    openUrl(code.rawValue).catch(() => toast("Couldn’t open the link", "failed"));
  };

  const title = () => (props.codes.length === 1 ? "Scanned code" : `${props.codes.length} codes scanned`);
  const hasLink = () => props.codes.some((code) => isWebUrl(code.rawValue));

  return (
    <Sheet
      open={props.open}
      onOpenChange={(isOpen) => {
        if (!isOpen) props.onDismiss();
      }}
      title={title()}
      footer={
        <Button class="w-full" variant={hasLink() ? "secondary" : "primary"} onPress={props.onScanAgain}>
          Scan Again
        </Button>
      }
    >
      <Each of={props.codes} key={codeKey}>
        {(code) => (
          <View class="gap-3 rounded-(--radius) bg-muted p-4">
            <View class="flex-row items-center gap-2">
              <Icon name={symbolIcon(code().format)} size="sm" tone="muted-foreground" />
              <Text class="text-sm font-medium text-muted-foreground">{formatNames[code().format]}</Text>
            </View>
            <View selectable>
              <Text class="line-clamp-4 text-base text-foreground">
                {code().rawValue}
              </Text>
            </View>
            <View class="flex-row gap-3">
              <If when={isWebUrl(code().rawValue)}>
                <Button class="flex-1" icon="external-link" onPress={() => open(code())}>
                  Open
                </Button>
              </If>
              <Button
                class="flex-1"
                variant="secondary"
                icon={copied() === codeKey(code()) ? "check" : "copy"}
                onPress={() => copy(code())}
              >
                Copy
              </Button>
            </View>
          </View>
        )}
      </Each>
    </Sheet>
  );
}
