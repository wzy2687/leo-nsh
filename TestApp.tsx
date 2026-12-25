// Each headless window gets isolated settings. Never load real personal scripts
// or write to the developer's myLeoSettings.leo from a UI test.
import { mount, Storage } from "nsh";
import { App } from "./src/Application";
import { settings } from "./src/settings";

settings.connectPersonalSettings((edits, next) => {
  void Storage.setItem("test:settings-edits", edits);
  void Storage.setItem("test:settings", JSON.stringify(next));
  return "";
});
mount(App);
