// Regenerate the checked-in offline assets with npm ci && npm run build.
import { build } from "esbuild";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { fileURLToPath } from "node:url";

process.chdir(fileURLToPath(new URL(".", import.meta.url)));
mkdirSync("dist", { recursive: true });
const read = path => readFileSync(path, "utf8");
function asset(name, data) {
  const bytes = gzipSync(data, { level: 9 });
  writeFileSync("dist/" + name + ".gz", bytes);
  console.log(name, bytes.length);
}

const result = await build({
  stdin: {
    contents: 'export {render} from "./render.mjs"; export {diagramKind, renderDiagram} from "./diagrams/index.mjs"; export {default as purify} from "dompurify";',
    resolveDir: process.cwd(),
  },
  bundle: true, write: false, minify: true, platform: "browser",
  external: ["./boards.js", "./infographic.js"],
  format: "iife", globalName: "LeoMarkdown", target: "es2022",
});
asset("renderer.js", result.outputFiles[0].contents);
asset("mermaid.js", readFileSync("node_modules/mermaid/dist/mermaid.min.js"));

// The worker scripts have no imports or network access. DOM renderers are lazy ES modules.
for (const name of ["layout", "vega", "echarts", "boards", "infographic"]) {
  const worker = ["layout", "vega", "echarts"].includes(name);
  const result = await build({
    absWorkingDir: process.cwd(), entryPoints: ["./diagrams/" + name + ".mjs"], platform: "browser", target: "es2022",
    bundle: true, minify: true, write: false, format: worker ? "iife" : "esm",
  });
  asset(name + ".js", result.outputFiles[0].contents);
}

const fonts = new Set();
const css = read("node_modules/katex/dist/katex.min.css")
  .replace(/src:url\((fonts\/[^)]+\.woff2)\)[^;}]+/g, (_, file) => {
    fonts.add(file);
    const data = readFileSync("node_modules/katex/dist/" + file).toString("base64");
    return 'src:url(data:font/woff2;base64,' + data + ') format("woff2")';
  });
if (!fonts.size || css.includes("url(fonts/")) throw Error("Unbundled KaTeX font");
asset("katex.css", css);

// Include notices for the distribution, including the dependencies of Mermaid's prebuilt bundle.
const notices = [];
const lock = JSON.parse(read("package-lock.json"));
for (const [dir, dep] of Object.entries(lock.packages)) {
  if (!dir || dep.dev || dep.optional || dir.includes("@types/") || dir === "node_modules/esbuild") continue;
  const files = readdirSync(dir).filter(name => /^(license|license-mit|copying)(\.md|\.txt)?$/i.test(name));
  const pkg = JSON.parse(read(dir + "/package.json"));
  let license = files.map(f => read(dir + "/" + f)).join("\n");
  if (pkg.name === "@viz-js/viz") license = read("graphviz-notices.txt");
  if (!license && ["@antv/event-emitter", "measury"].includes(pkg.name) && dep.license === "MIT") {
    const project = pkg.name === "measury" ? "Aarebecca/measury" : "antvis/event-emitter";
    license = "https://github.com/" + project + "\n" +
      read("node_modules/katex/LICENSE").replace(/^Copyright.*$/m, "Copyright (c) " + project + " contributors");
  }
  if (!license && ["strictdom", "fastdom"].includes(pkg.name)) {
    license = read(dir + "/README.md").split("## License")[1];
  }
  if (!license && ["rehype-katex", "remark-math"].includes(pkg.name) && dep.license === "MIT") {
    // Both packages give the MIT attribution in their README instead of a license file.
    const mit = read("node_modules/katex/LICENSE");
    license = mit.replace(/^Copyright.*$/m, "Copyright (c) " + pkg.author);
  }
  if (!license) throw Error("Missing notice for " + dir);
  notices.push(pkg.name + " " + pkg.version + " (" + dep.license + ")\n\n" + license.trim());
}
asset("licenses.txt", notices.join("\n\n----------------------------------------\n\n"));
