import { mount } from "nsh";
import { App } from "./src/Application";
import { store } from "./src/store";

store.connectPersonalSettings();
mount(App);
