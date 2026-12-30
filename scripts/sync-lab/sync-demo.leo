<?xml version="1.0" encoding="utf-8"?>
<leo_file xmlns:leo="https://leo-editor.github.io/leo-editor/namespaces/leo-python-editor/1.1">
<leo_header file_format="2"/>
<globals/>
<preferences/>
<find_panel_settings/>
<vnodes>
<v t="1957ab59-a0d1-4c47-8ce4-cfe8d4466cef" a="E"><vh>双机同步实验 · 从这里开始</vh>
<v t="9b37528a-9d5e-44c2-bfb5-d5744aae2b2f" a="E"><vh>机器 A · 试着修改正文</vh>
<v t="cb8a8d09-eed6-481c-a7a5-3f0d2975ac20"><vh>共享清单 · 克隆节点</vh></v>
</v>
<v t="f4804ded-8636-4e1c-83d9-94eb0ae47c4e" a="E"><vh>机器 B · 检查克隆</vh>
<v t="cb8a8d09-eed6-481c-a7a5-3f0d2975ac20"/>
</v>
<v t="b96ed590-adca-4326-811d-2c7a9226d621" a="E"><vh>@auto-md chapters.md</vh>
<v t="86b27355-1486-4eab-8935-57163c0821ea"><vh>第一章</vh></v>
<v t="e074091c-95e8-4062-ada7-139a8ad21bd1"><vh>第二章</vh></v>
</v>
<v t="4b34f133-e148-4c92-890a-a74131bbeee0"><vh>@edit reply.txt</vh></v>
<v t="9344c1a3-26b6-489a-851c-3aad44978bb2"><vh>图片附件 · 打开预览</vh></v>
</v>
</vnodes>
<tnodes>
<t tx="1957ab59-a0d1-4c47-8ce4-cfe8d4466cef">@language md
# 双机同步实验

当前编辑器是机器 A。机器 B 在后台运行。

1. 选中「第一章」，修改正文并按 Ctrl+S。
2. 打开 machine-b 目录，用记事本查看 chapters.md。
3. 在机器 B 修改 reply.txt 并保存。回到这里选中 @edit reply.txt 查看回信。
4. 点击左下角 Sync，在 sync-demo.leo 旁点 History 比较或恢复旧版本。

这份大纲、chapters.md 和 reply.txt 会一起恢复。图片有自己的版本历史。
</t>
<t tx="9b37528a-9d5e-44c2-bfb5-d5744aae2b2f">在下方写一行文字，保存后到 Sync 面板查看版本变化。
</t>
<t tx="cb8a8d09-eed6-481c-a7a5-3f0d2975ac20">@language md
- [ ] 修改任意一处清单
- [ ] 查看另一个位置的内容
- [ ] 保存并检查另一台机器
</t>
<t tx="f4804ded-8636-4e1c-83d9-94eb0ae47c4e">下面的共享清单与机器 A 分支的清单共用同一个 GNX。两处展开状态相互独立。
</t>
<t tx="b96ed590-adca-4326-811d-2c7a9226d621">@language markdown
</t>
<t tx="86b27355-1486-4eab-8935-57163c0821ea">在这里输入一段话，保存后到机器 B 查看。
</t>
<t tx="e074091c-95e8-4062-ada7-139a8ad21bd1">这一章可以用来对比版本。
</t>
<t tx="9344c1a3-26b6-489a-851c-3aad44978bb2">@language md
## 图片附件

![LeoNSH](images/lion.png)

这张图在两台机器的 images 文件夹里。
</t>
</tnodes>
</leo_file>
