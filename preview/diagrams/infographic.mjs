import { Infographic, parseSyntax, getFonts, setDefaultFont } from "@antv/infographic";
import { specification } from "./common.mjs";

// AntV normally appends stylesheets for every bundled font on first render.
for (const font of getFonts()) font.fontWeight = {};
setDefaultFont("sans-serif");

export async function render({ source, dark }) {
  const { options, errors } = source.startsWith("{")
    ? { options: specification(source), errors: [] }
    : parseSyntax(source);
  if (errors.length || !options.template || !options.data) throw Error("请检查模板名称和 data 内容");
  // No remote icons, images, custom HTML, or designer hooks in the offline reader.
  const { template, data } = options;
  const clean = JSON.parse(JSON.stringify(data), (key, value) =>
    ["icon", "image", "illustration", "resource", "style", "__proto__", "constructor", "prototype"].includes(key)
      ? undefined : value);
  const container = document.createElement("div");
  const graphic = new Infographic({
    container, editable: false, width: 800,
    theme: dark ? "dark" : "light", template, data: clean,
  });
  try {
    graphic.render();
    // AntV sets the final viewBox and visibility from a MutationObserver.
    await Promise.resolve();
    const svg = container.querySelector("svg");
    if (!svg) throw Error("未能生成信息图");
    return new XMLSerializer().serializeToString(svg);
  } finally {
    graphic.destroy();
  }
}
