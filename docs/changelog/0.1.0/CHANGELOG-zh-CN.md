# 0.1.0

首个发布的版本！

## 总览

![](main_page.png)

> Lapiz 0.1.0 的首页。图片来自 Dariusz Duchiewicz ，从 [Pexels](https://www.pexels.com/photo/bright-basket-of-oranges-and-apples-36492525/) 获取。

## 笔刷工具

![](brush_tool.png)

笔刷工具是 Lapiz 最重要的一个工具之一。但是他与别的软件中的笔刷不同，在他的底层，是基于 Shader Graph 的架构，而不是传统的固定滑块式的结构。

不妨接下来，我们看一看笔刷引擎长什么样：

### Lapiz 风格笔刷引擎

![](brush_graph_editor.png)

是的！在 Lapiz 中的笔刷，都是由一张张完全可自定义的图构成的，就像 Blender 中的几何节点和着色器节点一样！这允许你创造出几乎无限可能性的笔刷！

如果你对这种全新的笔刷结构感到新奇，不妨下载软件，打开笔刷编辑器，试着编辑 *Hard Round* 这一支笔刷吧！

### Photoshop 风格笔刷引擎

![](photoshop_style_brush.png)

当然，我深知使用图来编辑笔刷不是一件容易的事情，所以我选择在图引擎之上再抽象一层，引入高阶的笔刷引擎，例如我们目前实现的 Photoshop 风格的笔刷引擎。你可以看到，这里使用的是传统的滑块式，固定选项的引擎，在大多数情况下，这已足够你创作出自己想要的笔刷！

## 滤镜

与笔刷引擎类似，滤镜也同样运行在 GPU 上，由一连串的 Shader Graph 组成，你甚至可以自定义多 Pass 的滤镜效果！

![](filter_gaussian_blur.png)

图中展示了高斯模糊的效果。

## 保存

Lapiz 使用了自己的基于 sqlite 3 的文档，因此支持自动保存，你每做出一笔动作，例如画了一画，倒了一次油漆桶， Lapiz 就会立刻帮你无缝保存。在此期间，你不会感受到卡顿，你也不用担心设备突然故障导致文件损坏！

不过我实在是不知道如何用花哨的图片描述这一神奇的功能，所以就只能读读文字了 :/

## 油漆桶工具

![](bucket_tool.png)

同样运行在 GPU 上的油漆桶工具，提供了各种维度的参数可以使用，包括闭合间隙！

## 各类选区工具

![](selection_tool.png)

图中展示了矩形选区，椭圆选区，自由选区，多边形选区，和魔棒。

## 各类变换工具

![](free_transform.png)

自由变换工具

![](persp_transform.png)

透视变换工具

![](liquify_transform.png)

液化工具。由于运行在 GPU 上，所以速度非常快！（真的非常快！！）

## 其他页面

![](asset_manager.png)

资源管理器

![](settings_page.png)

设置页面

![](about_page.png)

关于页面
