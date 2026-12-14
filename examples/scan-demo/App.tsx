import { mount, View } from "nsh";
import { ScanScreen } from "./src/ScanScreen";
import { ToastHost } from "./src/ui";

function App() {
  return (
    <View class="flex-1 bg-background">
      <ScanScreen />
      <ToastHost />
    </View>
  );
}

mount(App);
