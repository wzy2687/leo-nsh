// The same pipeline is used by the offline browser bundle and the Node tests.
import { diagramLanguages } from "./diagrams/index.mjs";
import { unified } from "unified";
import remarkParse from "remark-parse";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import remarkCjk from "remark-cjk-friendly/parseOnly";
import remarkGemoji from "remark-gemoji";
import remarkRehype from "remark-rehype";
import rehypeKatex from "rehype-katex";
import rehypeHighlight from "rehype-highlight";
import rehypeStringify from "rehype-stringify";
import { all } from "lowlight";
import { visit } from "unist-util-visit";

const alerts = { note: "说明", tip: "提示", important: "重要", warning: "警告", caution: "注意" };
const text = value => ({ type: "text", value });
const element = (tag, children, properties = {}) => ({
  type: "custom", data: { hName: tag, hProperties: properties }, children,
});

function extensions() {
  return (tree, file) => {
    visit(tree, "blockquote", node => {
      const first = node.children[0]?.children?.[0];
      if (first?.type !== "text") return;
      const match = /^\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\](?:\s+|$)/i.exec(first.value);
      if (!match) return;
      const kind = match[1].toLowerCase();
      first.value = first.value.slice(match[0].length);
      node.data = { hName: "aside", hProperties: { className: ["alert", "alert-" + kind] } };
      node.children.unshift(element("strong", [text(alerts[kind])], { className: ["alert-label"] }));
    });
    visit(tree, "inlineMath", node => {
      // Common single-line display notation, in addition to fenced display math.
      if (file.value.startsWith("$$", node.position.start.offset)) {
        node.data.hProperties.className = ["language-math", "math-display"];
      }
    });
    visit(tree, "html", (node, index, parent) => {
      // Never accept raw markup from the outline.
      parent.children[index] = text(node.value);
    });
    // Operate on Markdown text nodes only. Code, formulas and link targets stay literal.
    visit(tree, "text", (node, index, parent) => {
      const value = node.value;
      if (!node.position || !/[=^~]/.test(value)) return;
      const raw = file.value.slice(node.position.start.offset, node.position.end.offset);
      let cursor = 0;
      const parts = [];
      let end = 0;
      for (const match of value.matchAll(/==([^\n=]+)==|\^([^\s^]+)\^|(?<!~)~([^\s~]+)~(?!~)/gu)) {
        const tag = match[1] ? "mark" : match[2] ? "sup" : "sub";
        const start = raw.indexOf(match[0], cursor);
        if (start < 0) continue;
        cursor = start + match[0].length;
        let unescaped = start;
        while (raw[unescaped - 1] === "\\") unescaped--;
        if ((start - unescaped) % 2) continue;
        if (match.index > end) parts.push(text(value.slice(end, match.index)));
        parts.push(element(tag, [text(match[1] || match[2] || match[3])]));
        end = match.index + match[0].length;
      }
      if (end) {
        if (end < value.length) parts.push(text(value.slice(end)));
        parent.children.splice(index, 1, ...parts);
        return index + parts.length;
      }
    });
  };
}

function decoded(url) {
  try { return decodeURI(url); } catch { return url; }
}

function resources() {
  return (tree, { data: { id, images } }) => {
    // Footnotes in independently updated sections must not share HTML ids.
    const prefix = "node-" + id + "-";
    visit(tree, "element", node => {
      const p = node.properties;
      if (p.id) p.id = prefix + p.id;
      if (p.ariaDescribedBy) p.ariaDescribedBy = p.ariaDescribedBy.map(ref => prefix + ref);
      if (node.tagName === "a") {
        const href = p.href || "";
        if (href.startsWith("#user-content-fn")) p.href = "#" + prefix + href.slice(1);
        else if (/^https?:\/\//i.test(href)) {
          p.target = "_blank";
          p.rel = ["noopener", "noreferrer"];
        } else if (!href.startsWith("#") && !/^mailto:/i.test(href)) delete p.href;
      }
      if (node.tagName === "img") {
        const index = images.findIndex(url => decoded(url) === decoded(p.src));
        if (index >= 0) {
          p.src = "image/" + id + "/" + index;
          p.decoding = "async";
        } else {
          node.tagName = "span";
          node.properties = { className: ["image-missing"] };
          node.children = [text("图片不可用 · " + (p.alt || p.src.slice(0, 80)))];
        }
      }
    });
  };
}

const processor = unified()
  .use(remarkParse)
  .use(remarkGfm, { singleTilde: false })
  .use(remarkCjk)
  .use(remarkMath)
  .use(remarkGemoji)
  .use(extensions)
  .use(remarkRehype, { footnoteLabel: "脚注", footnoteBackLabel: "返回正文" })
  .use(resources)
  .use(rehypeKatex, { trust: false, maxSize: 20, maxExpand: 1000 })
  .use(rehypeHighlight, { languages: all, plainText: [...diagramLanguages, "text", "plain"] })
  .use(rehypeStringify)
  .freeze();

export function render(markdown, id, images = []) {
  return String(processor.processSync({ value: markdown, data: { id, images } }));
}
