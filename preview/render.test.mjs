import test from "node:test";
import assert from "node:assert/strict";
import { render } from "./render.mjs";

test("GFM tables, task lists, strikethrough and emphasis next to CJK punctuation", () => {
  const html = render("甲 | 乙\n-- | --\n1 | 2\n\n- [x] 中文**强调。**继续 ~~删除~~ :rocket:", 1);
  assert.match(html, /<table>[\s\S]*<td>2<\/td>/);
  assert.match(html, /type="checkbox" checked disabled/);
  assert.match(html, /中文<strong>强调。<\/strong>继续 <del>删除<\/del> 🚀/);
});

test("alerts and inline extensions leave escaped markers and code alone", () => {
  const html = render("> [!TIP]\n> H~2~O x^2^ \\==重点== ==重点== `==代码==`", 3);
  assert.match(html, /<aside class="alert alert-tip">/);
  assert.match(html, /H<sub>2<\/sub>O x<sup>2<\/sup> ==重点== <mark>重点<\/mark> <code>==代码==<\/code>/);
  assert.doesNotMatch(render("> [!OTHER]\n> 文字", 1), /<aside/);
});

test("inline and display math, language highlighting and Mermaid source", () => {
  const html = render("$x^2$\n\n$$y = 2$$\n\n$$\nz = 3\n$$\n\n```rust\nfn test() {}\n```\n\n```mermaid\ngraph LR\n A-->B\n```", 1);
  assert.equal(html.match(/class="katex"/g).length, 3);
  assert.equal(html.match(/class="katex-display"/g).length, 2);
  assert.match(html, /class="hljs-keyword">fn/);
  assert.match(html, /<code class="language-mermaid">graph LR/);
});

test("footnotes and their back links belong to the individual node occurrence", () => {
  for (const id of [1, 2]) {
    const html = render("内容[^1]\n\n[^1]: 注释", id);
    const links = Array.from(html.matchAll(/href="#([^"]+)"/g), m => m[1]);
    assert.equal(links.length, 2);
    for (const ref of links) {
      assert(ref.startsWith("node-" + id + "-"));
      assert(html.includes('id="' + ref + '"'));
    }
    assert(html.includes('aria-describedby="node-' + id + '-footnote-label"'));
  }
});

test("raw HTML remains text and only safe link targets are emitted", () => {
  const html = render('<script>alert(1)</script>\n\n<img src="x" onerror="bad()">\n\n[bad](javascript:alert) [ok](https://example.com)', 4);
  assert.doesNotMatch(html, /<script|<img|href="javascript:/i);
  assert.match(html, /href="https:\/\/example.com" target="_blank" rel="noopener noreferrer"/);
});

test("images only use indices supplied by the local server", () => {
  const html = render("![本地][art]\n\n[art]: %E5%9B%BE%20x.png\n\n![远程](https://example.com/test.png)\n\n![未列出](y.png)", 8, ["图 x.png"]);
  assert.match(html, /<img src="image\/8\/0" alt="本地"/);
  assert.equal(html.match(/<img/g).length, 1);
  assert.equal(html.match(/image-missing/g).length, 2);
});
