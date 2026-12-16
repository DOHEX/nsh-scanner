import { effect, lifecycle, signal, untracked, View } from "nsh";
import { AppSettings } from "nsh/mobile";
import { type CameraAccess, Scanner } from "nsh-scanner";
import { Viewfinder } from "./Viewfinder";
import { Button, EmptyState, toast } from "./ui";

type Phase = "checking" | "unavailable" | "explain" | "denied" | "scanning";

const phases: Record<CameraAccess, Phase> = {
  granted: "scanning",
  notDetermined: "explain",
  denied: "denied",
  unavailable: "unavailable",
  // A build without the camera's permission: nothing the user can do.
  undeclared: "unavailable",
};

/** The scanner as the camera allows it: what the user can scan with, and what they must do first. */
export function ScanScreen() {
  const phase = signal<Phase>("checking");
  const asking = signal(false);

  const check = async () => {
    const available = await Scanner.available();
    phase.set(available ? phases[Scanner.access()] : "unavailable");
  };
  void check();

  // The user may allow the camera in Settings and come back.
  effect(() => {
    if (lifecycle() !== "active" || untracked(phase) !== "denied") return;
    phase.set(phases[Scanner.access()]);
  });

  const allow = async () => {
    asking.set(true);
    try {
      phase.set(phases[await Scanner.requestAccess()]);
    } finally {
      asking.set(false);
    }
  };

  const openSettings = async () => {
    try {
      const { opened } = await AppSettings.open();
      if (!opened) toast("Couldn’t open Settings", "failed");
    } catch {
      toast("Couldn’t open Settings", "failed");
    }
  };

  const screen = () => {
    switch (phase()) {
      case "checking":
        return null;
      case "unavailable":
        return (
          <EmptyState
            icon="camera-off"
            title="No camera to scan with"
            description="This device has no camera the scanner can use."
          />
        );
      case "explain":
        return (
          <EmptyState
            icon="camera"
            title="Scan with your camera"
            description="The camera reads codes as you point at them. Nothing is recorded or saved."
            action={
              <Button disabled={asking()} onPress={allow}>
                Allow Camera
              </Button>
            }
          />
        );
      case "denied":
        return (
          <EmptyState
            icon="lock"
            title="Camera access is off"
            description="Allow the camera for this app in Settings to scan codes."
            action={
              <Button icon="settings" onPress={openSettings}>
                Open Settings
              </Button>
            }
          />
        );
      case "scanning":
        return <Viewfinder onDenied={() => phase.set("denied")} onUnavailable={() => phase.set("unavailable")} />;
    }
  };

  return <View class="flex-1 bg-background">{screen()}</View>;
}
