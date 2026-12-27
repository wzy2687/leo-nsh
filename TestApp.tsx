// Each headless window gets isolated settings. Never load real personal scripts
// or write to the developer's mySettings.leo from a UI test.
import { mount, Storage } from "nsh";
import { App } from "./src/Application";
import { settings } from "./src/settings";

settings.connectPersonalSettings((edits, next) => {
  void Storage.setItem("test:settings-edits", edits);
  void Storage.setItem("test:settings", JSON.stringify(next));
  return "";
});
// What the app does at start with the settings of an earlier build, on what a test hands over.
void Storage.getItem("test:earlier-settings").then((raw) => {
  if (raw) void Storage.setItem("test:earlier-taken", String(settings.adoptEarlier(JSON.parse(raw))));
});
mount(App);
