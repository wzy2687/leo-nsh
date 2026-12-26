<?xml version="1.0" encoding="utf-8"?>
<leo_file xmlns:leo="https://leo-editor.github.io/leo-editor/namespaces/leo-python-editor/1.1">
<leo_header file_format="2"/>
<globals/>
<preferences/>
<find_panel_settings/>
<vnodes>
<v t="demo.20261216090000.1" a="E"><vh>从大纲到文档</vh>
<v t="demo.20261216090000.2" a="E"><vh>编辑与预览</vh>
<v t="demo.20261216090000.3"><vh>&lt;&lt; 示例代码 &gt;&gt;</vh></v>
</v>
<v t="demo.20261216090000.4"><vh>表格与脚注</vh></v>
<v t="demo.20261216090000.5"><vh>本地图片</vh></v>
<v t="demo.20261216090000.6"><vh>试试自动定位</vh></v>
</v>
</vnodes>
<tnodes>
<t tx="demo.20261216090000.1"><![CDATA[@language md
右键点击根节点，选择 **Preview Subtree in Browser**。在页面右上角切换阅读主题。

中文**强调。**这里还可以写 ==重点标记==、H~2~O 和 x^2^。
]]></t>
<t tx="demo.20261216090000.2"><![CDATA[> [!TIP]
> 试着修改图中的文字，浏览器会在输入时更新。

```mermaid
flowchart LR
  A[编辑节点] --> B[增量更新] --> C[浏览器预览]
```

行内公式 $E = mc^2$ 与独立公式可以一起使用。

$$
\int_0^1 x^2 \,dx=\frac{1}{3}
$$

<< 示例代码 >>
]]></t>
<t tx="demo.20261216090000.3"><![CDATA[```rust
fn main() {
    println!("Hello, LeoNSH!");
}
```
]]></t>
<t tx="demo.20261216090000.4"><![CDATA[| 写法 | 效果 |
| :--- | :--- |
| `~~删去~~` | ~~删去~~ |
| `:rocket:` | :rocket: |
| `[^1]` | 脚注[^1] |

- [x] 切换阅读主题
- [ ] 修改最后一个节点的正文

[^1]: 同一个节点里的脚注和正文可以互相跳转。
]]></t>
<t tx="demo.20261216090000.5"><![CDATA[@path ../assets
这张图来自项目中的 `assets` 目录。

![LeoNSH 图标](app-icon.png)
]]></t>
<t tx="demo.20261216090000.6"><![CDATA[> [!NOTE]
> 把浏览器滚回顶部，然后在 LeoNSH 中修改这行文字。即使没有保存，预览也会回到这一节。

试着选中大纲里的 `<< 示例代码 >>`，浏览器会定位到引用它的“编辑与预览”。
]]></t>
</tnodes>
</leo_file>
