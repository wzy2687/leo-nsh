<?xml version="1.0" encoding="utf-8"?>
<leo_file xmlns:leo="https://leo-editor.github.io/leo-editor/namespaces/leo-python-editor/1.1">
<leo_header file_format="2"/>
<globals/>
<preferences/>
<find_panel_settings/>
<vnodes>
<v t="demo.20261216230000.0" a="E"><vh>专业图表示例</vh>
<v t="demo.20261216230000.1"><vh>实时数据 · ECharts</vh></v>
<v t="demo.20261216230000.2"><vh>服务依赖 · Graphviz</vh></v>
<v t="demo.20261216230000.3"><vh>请求时序 · PlantUML</vh></v>
<v t="demo.20261216230000.4"><vh>分类统计 · Vega-Lite</vh></v>
<v t="demo.20261216230000.5"><vh>数据映射 · Vega</vh></v>
<v t="demo.20261216230000.6"><vh>工作流 · 信息图</vh></v>
<v t="demo.20261216230000.7"><vh>图形交换 · draw.io</vh></v>
<v t="demo.20261216230000.8"><vh>知识关联 · JSON Canvas</vh></v>
<v t="demo.20261216230000.9"><vh>原有流程图 · Mermaid</vh></v>
</v>
</vnodes>
<tnodes>
<t tx="demo.20261216230000.0"><![CDATA[@language md
右键根节点，选择 **Preview Subtree in Browser**。打开第一个子节点，把周五的完成数从 51 改成 32，折线会随输入更新。以下数据均为示例。
]]></t>
<t tx="demo.20261216230000.1"><![CDATA[```echarts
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
<t tx="demo.20261216230000.2"><![CDATA[```dot
digraph services {
  rankdir=LR
  node [shape=box style=rounded margin="0.22,0.14"]
  "客户端" -> "网关" -> {"查询服务" "写入服务"}
  "查询服务" -> "缓存"
  "写入服务" -> "数据库"
}
```
]]></t>
<t tx="demo.20261216230000.3"><![CDATA[```plantuml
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
<t tx="demo.20261216230000.4"><![CDATA[```vega-lite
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
<t tx="demo.20261216230000.5"><![CDATA[```vega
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
<t tx="demo.20261216230000.6"><![CDATA[```infographic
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
<t tx="demo.20261216230000.7"><![CDATA[```drawio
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
<t tx="demo.20261216230000.8"><![CDATA[```canvas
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
<t tx="demo.20261216230000.9"><![CDATA[```mermaid
flowchart LR
  A[节点正文] --> B[浏览器预览]
  B --> C[目录定位]
```
]]></t>
</tnodes>
</leo_file>
