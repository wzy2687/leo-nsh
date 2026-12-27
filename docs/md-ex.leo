<?xml version="1.0" encoding="utf-8"?>
<leo_file xmlns:leo="https://leo-editor.github.io/leo-editor/namespaces/leo-python-editor/1.1">
<leo_header file_format="2"/>
<globals/>
<preferences/>
<find_panel_settings/>
<vnodes>
<v t="mdex.20261227090000.1" a="E"><vh>Markdown 与图表示例</vh>
<v t="mdex.20261227090000.2" a="E"><vh>第一期 · Markdown 排版</vh>
<v t="mdex.20261227090000.3"><vh>中文、强调与标记</vh></v>
<v t="mdex.20261227090000.4"><vh>段落、引用与链接</vh></v>
<v t="mdex.20261227090000.5"><vh>有序列表与任务清单</vh></v>
<v t="mdex.20261227090000.6"><vh>表格与对齐</vh></v>
<v t="mdex.20261227090000.7"><vh>脚注与回链</vh></v>
<v t="mdex.20261227090000.8"><vh>五种提示框</vh></v>
<v t="mdex.20261227090000.9"><vh>行内公式与独立公式</vh></v>
<v t="mdex.20261227090000.10"><vh>代码高亮与缩进</vh></v>
<v t="mdex.20261227090000.11"><vh>本地图片与 @path</vh></v>
<v t="mdex.20261227090000.39"><vh>流程图 · Mermaid</vh></v>
</v>
<v t="mdex.20261227090000.12" a="E"><vh>Leo · 节点与正文</vh>
<v t="mdex.20261227090000.13" a="E"><vh>在正文中展开专题</vh>
<v t="mdex.20261227090000.14"><vh>&lt;&lt; 专题 &gt;&gt;</vh></v>
<v t="mdex.20261227090000.15"><vh>&lt;&lt; 计算平均值 &gt;&gt;</vh></v>
</v>
<v t="mdex.20261227090000.16"><vh>编辑计划</vh>
<v t="mdex.20261227090000.25"><vh>同一段话，两处引用</vh></v>
</v>
<v t="mdex.20261227090000.17"><vh>发布清单</vh>
<v t="mdex.20261227090000.25"/>
</v>
<v t="mdex.20261227090000.18"><vh>@ignore 编辑备忘</vh></v>
</v>
<v t="mdex.20261227090000.19" a="E"><vh>第二期 · 专业图表</vh>
<v t="mdex.20261227090000.31"><vh>柱状图与折线图 · ECharts</vh></v>
<v t="mdex.20261227090000.34"><vh>分类统计 · Vega-Lite</vh></v>
<v t="mdex.20261227090000.35"><vh>数据映射 · Vega</vh></v>
<v t="mdex.20261227090000.32"><vh>服务依赖 · Graphviz</vh></v>
<v t="mdex.20261227090000.33"><vh>请求时序 · PlantUML</vh></v>
<v t="mdex.20261227090000.36"><vh>工作流 · AntV 信息图</vh></v>
<v t="mdex.20261227090000.37"><vh>图形交换 · draw.io</vh></v>
<v t="mdex.20261227090000.38"><vh>知识关联 · JSON Canvas</vh></v>
</v>
<v t="mdex.20261227090000.20"><vh>试试实时定位</vh></v>
</v>
</vnodes>
<tnodes>
<t tx="mdex.20261227090000.1"><![CDATA[@language md
@wrap
右键左侧的「Markdown 与图表示例」，可以选择两种预览方式。

- **Preview Subtree in Browser** 展开整本内容，适合从头阅读。开启「反向同步」后，点击目录、标题或正文即可在 LeoNSH 中定位。点击展开的 `<< 专题 >>` 内容会定位到引用它的章节。滚动、选取文字和点击普通链接不改变编辑器的选中节点。
- **Preview Subtree as Mind Map** 左侧显示导图，右侧显示所选节点的正文。默认可以独立浏览，LeoNSH 中的选择和编辑仍会实时更新到网页。

两种预览的「反向同步」开关都在网页右上角，默认关闭。开启后，点击目录或导图末尾的「试试实时定位」。LeoNSH 的大纲会滚到该节点，正文也会跟着切换。使用导图时，再点「在正文中展开专题」和右侧的 `<< 专题 >>` 链接，观察大纲如何选中定义节点。用备注上方的返回箭头回到原文。

把编辑器和浏览器并排放置，试试实时更新。

1. 选中「表格与对齐」，改动一个数字，不必保存就能看到结果。
2. 选中「柱状图与折线图 · ECharts」，把周五的完成数从 51 改为 32。
3. 用网页右上角的菜单切换 GitHub、Solarized、深色和中文阅读主题。

从 Help 打开的副本可以直接试改。想保留修改，请用 **File → Save As** 另存一份。
]]></t>
<t tx="mdex.20261227090000.2"><![CDATA[选中左侧节点查看原始写法。每个节点单独解析，表格、脚注和代码块都要在同一个节点内写完整。
]]></t>
<t tx="mdex.20261227090000.3"><![CDATA[中文**强调。**后面可以紧跟汉字。*斜体*、**粗体**和 ***粗斜体*** 可以混排。

把 ~~草稿~~ 改成 ==定稿==，再按 `Ctrl+S` 保存。:rocket:

一杯水是 H~2~O，长方形面积可以用 cm^2^ 表示。

对照源码时，用反引号保留原样，例如 `==重点==`、`x^2^`。
]]></t>
<t tx="mdex.20261227090000.4"><![CDATA[### 观测记录

清晨沿河向东走了两公里。\
上一行末尾的反斜杠会让这句话另起一行。

> 先听水声，再找桥的位置。
>
> > 桥下的石阶在雨后会很滑。

---

参考 [Leo Editor](https://leo-editor.github.io/leo-editor/)，或访问 <https://github.com/longbridge/nsh>。

直接输入的 HTML 会按文本显示，例如 <kbd>Enter</kbd>。
]]></t>
<t tx="mdex.20261227090000.5"><![CDATA[1. 收集资料
   - 整理笔记
   - 标记出处
2. 编写初稿
3. 复核并发布

- [x] 检查表格和公式
- [x] 验证图片路径
- [ ] 在源码中把本行的空格改成 x
]]></t>
<t tx="mdex.20261227090000.6"><![CDATA[| 站点 | 天气 | 海拔（米） |
| :--- | :---: | ---: |
| 河谷 | 晴 | 220 |
| 山腰 | 多云 | 685 |
| 山顶 | 雾 | 1230 |

下面这张表省略了两侧的竖线。

物品 | 数量 | 单位
:--- | ---: | :---:
水 | 2 | 瓶
地图 | 1 | 张
]]></t>
<t tx="mdex.20261227090000.7"><![CDATA[今天在山谷里记录了两种鸟[^birds]。同一条脚注可以再次引用[^birds]。

脚注定义写在当前节点里，点末尾的回链可返回正文[^back]。

[^birds]: 白鹡鸰和灰鹡鸰，常在溪流附近活动。
[^back]: 每个节点的脚注单独编号。
]]></t>
<t tx="mdex.20261227090000.8"><![CDATA[> [!NOTE]
> 每个节点的标题会自动加入网页目录。

> [!TIP]
> 折叠大纲分支后，网页仍会展示其中的内容。

> [!IMPORTANT]
> 在根节点启动预览，才能看到所有章节。

> [!WARNING]
> 图表代码未写完时，网页可能暂时显示源码。

> [!CAUTION]
> 分享文档前，检查本地图片和示例数据是否适合公开。
]]></t>
<t tx="mdex.20261227090000.9"><![CDATA[行内公式 $E = mc^2$ 可以放在句子中。

整行公式使用两对美元符号。

$$a^2+b^2=c^2$$

多行公式也可以对齐。

$$
\begin{aligned}
S_n &= 1+2+\cdots+n \\
    &= \frac{n(n+1)}{2}
\end{aligned}
$$
]]></t>
<t tx="mdex.20261227090000.10"><![CDATA[围栏后的语言名决定配色。以下两个例子都计算前三个正整数的平方和。

```python
def sum_of_squares(n):
    return sum(i * i for i in range(1, n + 1))

print(sum_of_squares(3))
```

```rust
fn main() {
    let sum: i32 = (1..=3).map(|n| n * n).sum();
    println!("{sum}");
}
```

缩进四个空格会保留文字原貌。

    **不会加粗**   H~2~O   ==原样显示==
]]></t>
<t tx="mdex.20261227090000.11"><![CDATA[@path ../assets
相对路径从大纲文件所在目录开始，子节点还可以继承父节点的 `@path`。下面的图片使用引用式链接。

![LeoNSH 狮子图标][logo]

[logo]: app-icon.png

行内写法是 `![LeoNSH 狮子图标](app-icon.png)`。内置示例附带这张图，另存到其他目录后请把 `@path` 指向自己的图片目录。
]]></t>
<t tx="mdex.20261227090000.39"><![CDATA[用箭头连接节点。把「目录定位」改成「更新章节」，观察网页中的标签变化。

```mermaid
flowchart LR
  A[节点正文] --> B[浏览器预览]
  B --> C[目录定位]
```
]]></t>
<t tx="mdex.20261227090000.12"><![CDATA[这一组展示大纲如何参与排版。试着在编辑器里点选不同节点，浏览器会自动定位到对应章节。
]]></t>
<t tx="mdex.20261227090000.13"><![CDATA[整篇预览会在两条横线之间展开专题正文。导图预览会显示链接，点击后可以查看定义节点的备注。

---

<< 专题 >>

---

缩进四个空格引用代码段，整篇预览会保留每行的缩进。导图中仍然可以点击这个引用。

    << 计算平均值 >>
]]></t>
<t tx="mdex.20261227090000.14"><![CDATA[**观察方法**　选中这个专题并修改文字，浏览器会跟随到引用它的章节。
]]></t>
<t tx="mdex.20261227090000.15"><![CDATA[def mean(values):
    return sum(values) / len(values)
]]></t>
<t tx="mdex.20261227090000.16"><![CDATA[展开「编辑计划」和「发布清单」，两处的子节点共享同一份正文。
]]></t>
<t tx="mdex.20261227090000.25"><![CDATA[本周计划发布 **3 篇**笔记。把数字改成 5，另一个克隆位置也会同步。
]]></t>
<t tx="mdex.20261227090000.17"><![CDATA[这里引用的是同一个节点。改动正文后，对照两处内容。
]]></t>
<t tx="mdex.20261227090000.18"><![CDATA[这段备忘只留在大纲中，浏览器预览会跳过这里和所有子节点。
]]></t>
<t tx="mdex.20261227090000.19"><![CDATA[图表由浏览器离线绘制。JSON 示例使用双引号和内联数据。选择任意一节，修改源码即可更新图像。
]]></t>
<t tx="mdex.20261227090000.31"><![CDATA[蓝色柱子表示计划，绿色折线表示完成量。在 `series` 中修改最后一个数试试。

```echarts
{
  "color": ["#347acb", "#26a38b"],
  "legend": {"top": 12, "data": ["计划", "完成"]},
  "grid": {"bottom": 36, "left": 44, "right": 24},
  "xAxis": {"type": "category", "data": ["周一", "周二", "周三", "周四", "周五"]},
  "yAxis": {"type": "value"},
  "series": [
    {"name": "计划", "type": "bar", "data": [24, 30, 36, 40, 48]},
    {"name": "完成", "type": "line", "smooth": true, "data": [20, 26, 38, 35, 51]}
  ]
}
```
]]></t>
<t tx="mdex.20261227090000.34"><![CDATA[把「布局」的耗时从 42 改为 24，比较三个阶段的用时。围栏名也可使用 `vegalite`。

```vega-lite
{
  "width": 560, "height": 180,
  "data": {"values": [
    {"阶段": "解析", "耗时": 18},
    {"阶段": "布局", "耗时": 42},
    {"阶段": "绘制", "耗时": 28}
  ]},
  "mark": {"type": "bar", "color": "#248d83", "cornerRadiusEnd": 5},
  "encoding": {
    "x": {"field": "耗时", "type": "quantitative", "title": "耗时 (ms)"},
    "y": {"field": "阶段", "type": "nominal", "title": null}
  }
}
```
]]></t>
<t tx="mdex.20261227090000.35"><![CDATA[每一个数字控制一个圆的大小。修改 `size` 表达式中的系数，比较圆的面积。

```vega
{
  "width": 540, "height": 88, "padding": 18,
  "data": [{"name":"steps", "values":[1,2,3,4,5,6]}],
  "marks": [{"type":"symbol", "from":{"data":"steps"}, "encode":{"enter":{
    "x":{"signal":"datum.data * 82 - 24"}, "y":{"value":44},
    "size":{"signal":"datum.data * 480"}, "fill":{"value":"#347acb"}
  }}}]
}
```
]]></t>
<t tx="mdex.20261227090000.32"><![CDATA[用 DOT 描述服务之间的调用关系。把 `rankdir=LR` 改为 `rankdir=TB`，观察布局方向。围栏名也可使用 `graphviz`。

```dot
digraph services {
  rankdir=LR
  node [shape=box style=rounded margin="0.22,0.14"]
  "客户端" -> "网关" -> {"查询服务" "写入服务"}
  "查询服务" -> "缓存"
  "写入服务" -> "数据库"
}
```
]]></t>
<t tx="mdex.20261227090000.33"><![CDATA[从上往下阅读消息。可以在结束标记前加一行 `browser --> editor : 已完成`。围栏名也可使用 `puml`。

```plantuml
@startuml
participant "编辑器" as editor
participant "预览服务" as server
participant "浏览器" as browser
editor -> server : 更新节点
server -> browser : 推送变更
browser -> browser : 局部渲染
@enduml
```
]]></t>
<t tx="mdex.20261227090000.36"><![CDATA[每个步骤由标签和说明组成。试着在校对和发布之间加一步「试读」。

```infographic
infographic sequence-steps-simple
data
  title 文档发布流程
  items
    - label 编写
      desc 整理大纲与资料
    - label 校对
      desc 检查正文与图表
    - label 发布
      desc 导出最终文档
```
]]></t>
<t tx="mdex.20261227090000.37"><![CDATA[使用 draw.io XML 描述图形和连线。多页文档预览第一页。围栏名也可使用 `draw.io`。

```drawio
<mxGraphModel>
  <root>
    <mxCell id="0"/>
    <mxCell id="1" parent="0"/>
    <mxCell id="a" value="开发" style="rounded=1;fillColor=#dae8fc;strokeColor=#4b78b0;fontColor=#1d4464;" vertex="1" parent="1">
      <mxGeometry x="10" y="20" width="132" height="54" as="geometry"/>
    </mxCell>
    <mxCell id="b" value="交付" style="ellipse;fillColor=#d5e8d4;strokeColor=#44865b;fontColor=#245c37;" vertex="1" parent="1">
      <mxGeometry x="270" y="20" width="132" height="54" as="geometry"/>
    </mxCell>
    <mxCell id="link" value="测试通过" edge="1" parent="1" source="a" target="b">
      <mxGeometry relative="1" as="geometry"/>
    </mxCell>
  </root>
</mxGraphModel>
```
]]></t>
<t tx="mdex.20261227090000.38"><![CDATA[修改中间卡片的坐标，观察连线随之移动。围栏名也可使用 `json-canvas` 或 `jsoncanvas`。

```canvas
{
  "nodes": [
    {"id":"a","type":"text","text":"问题","x":0,"y":0,"width":150,"height":72,"color":"5"},
    {"id":"b","type":"text","text":"假设","x":250,"y":0,"width":150,"height":72,"color":"6"},
    {"id":"c","type":"text","text":"实验","x":500,"y":0,"width":150,"height":72,"color":"4"}
  ],
  "edges": [
    {"id":"ab","fromNode":"a","toNode":"b","label":"提出"},
    {"id":"bc","fromNode":"b","toNode":"c","label":"验证"}
  ]
}
```
]]></t>
<t tx="mdex.20261227090000.20"><![CDATA[先把网页滚回顶部，再选中这个节点并修改最后一句话。浏览器会回到这里，其他章节保持原状。

**本次试读完成。**
]]></t>
</tnodes>
</leo_file>
