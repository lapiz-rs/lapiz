# 0.1.0

[简体中文](CHANGELOG-zh-CN.md)

Our very first release!

## Overview

![](main_page.png)

> The home screen of Lapiz 0.1.0. Photo by Dariusz Duchiewicz on [Pexels](https://www.pexels.com/photo/bright-basket-of-oranges-and-apples-36492525/).

## Brush Tool

![](brush_tool.png)

The brush tool is one of the most important tools in Lapiz. Unlike brushes in other software, however, it is built on a Shader Graph architecture under the hood rather than a traditional fixed-slider setup.

Let's take a look at what the brush engine looks like:

### Lapiz-Style Brush Engine

![](brush_graph_editor.png)

Yes! Brushes in Lapiz are built from fully customizable node graphs, just like Geometry Nodes and Shader Nodes in Blender! This unlocks virtually limitless possibilities for brush creation!

If you're curious about this brand-new brush architecture, go ahead and download Lapiz, open the brush editor, and try editing the *Hard Round* brush!

### Photoshop-Style Brush Engine

![](photoshop_style_brush.png)

Of course, I know very well that editing brushes with node graphs isn't easy, so I added a higher-level abstraction on top of the graph engine to support high-level brush engines—such as the Photoshop-style brush engine we currently provide. As you can see, it uses a traditional slider-based interface with fixed options, which is more than enough to create the brushes you want in most cases!

## Filters

Much like the brush engine, filters also run on the GPU and are composed of a chain of Shader Graphs—you can even customize multi-pass filter effects!

![](filter_gaussian_blur.png)

Shown above is the Gaussian Blur effect.

## Saving

Lapiz uses its own SQLite 3-based document format, which enables automatic saving. Every time you make an action—such as drawing a stroke or using the paint bucket—Lapiz seamlessly saves it right away. You won't feel any stutter while it happens, and you don't have to worry about a sudden device failure corrupting your file!

That said, I really have no idea how to show off this magical feature with a fancy screenshot, so you'll just have to settle for text :/

## Paint Bucket Tool

![](bucket_tool.png)

The paint bucket tool also runs on the GPU and offers a wide range of parameters to tweak, including gap closing!

## Selection Tools

![](selection_tool.png)

Shown above are the Rectangle Selection, Ellipse Selection, Freehand Selection, Polygonal Selection, and Magic Wand tools.

## Transform Tools

![](free_transform.png)

Free Transform tool

![](persp_transform.png)

Perspective Transform tool

![](liquify_transform.png)

Liquify tool. Because it runs on the GPU, it's blazingly fast! (Seriously fast!!)

## Other Pages

![](asset_manager.png)

Asset Manager

![](settings_page.png)

Settings Page

![](about_page.png)

About Page
