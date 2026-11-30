use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use ::image::{ImageFormat, RgbaImage, load_from_memory_with_format};
use anyhow::Result;
use futures::{
    channel::oneshot,
    future::{AbortHandle, Abortable, BoxFuture, FutureExt as _},
};
use iced_core::{
    ContentFit, Element, Event, Layout, Length, Point, Rectangle, Shell, Size, Theme, Widget,
    image::{self, Handle, Renderer as _},
    layout,
    pointer::mouse,
    renderer,
    time::Instant,
    widget::{self, tree},
    window::RedrawRequest,
};
use iced_futures::{Executor as _, backend::native::smol::Executor};
use lapiz_assets::{
    AssetAppExt as _,
    asset::{AssetHandle, UntypedAssetId},
};
use lapiz_runtime::{Renderer, global::Globals};
use tempfile::NamedTempFile;

use crate::{
    asset::BrushPreset,
    engine::{BrushEngine, BrushEngineId, BrushEngineRegistryExt as _},
    render::stroke_preview::{
        CACHED_STROKE_PREVIEW_SIZE, generate_stroke_preview, generate_stroke_preview_compiled,
    },
};

pub struct BrushPreview<'a, E: BrushEngine> {
    handle: AssetHandle<E::Brush>,
    globals: &'a Globals,
}

impl<'a, E: BrushEngine> BrushPreview<'a, E> {
    pub fn new(handle: AssetHandle<E::Brush>, globals: &'a Globals) -> Self {
        Self { handle, globals }
    }
}

impl<'a, Message, E: BrushEngine> From<BrushPreview<'a, E>>
    for Element<'a, Message, Theme, Renderer>
{
    fn from(value: BrushPreview<'a, E>) -> Self {
        let asset_id = value.handle.id().into_untyped();
        let metadata = value.handle.metadata().ok();
        let revision = metadata
            .as_ref()
            .filter(|metadata| !metadata.in_memory)
            .map(|metadata| metadata.revision);
        let generation = metadata
            .as_ref()
            .map_or(0, |metadata| metadata.revision.into());

        Element::new(Preview {
            key: PreviewKey {
                asset_id: Some(asset_id),
                revision,
                generation,
            },
            disk_cache: revision.map(|revision| DiskCacheKey { asset_id, revision }),
            generate: Box::new(move || generate_stroke_preview::<E>(&value.handle, value.globals)),
        })
    }
}

pub struct BrushPreviewCompiled<'a> {
    brush: BrushPreset,
    asset_id: Option<UntypedAssetId>,
    globals: &'a Globals,
    generation: u64,
}

impl<'a> BrushPreviewCompiled<'a> {
    pub fn new(brush: BrushPreset, asset_id: Option<UntypedAssetId>, globals: &'a Globals) -> Self {
        Self {
            brush,
            asset_id,
            globals,
            generation: 0,
        }
    }

    pub fn generation(mut self, generation: u64) -> Self {
        self.generation = generation;
        self
    }
}

impl<'a, Message> From<BrushPreviewCompiled<'a>> for Element<'a, Message, Theme, Renderer> {
    fn from(value: BrushPreviewCompiled<'a>) -> Self {
        Element::new(Preview {
            key: PreviewKey {
                asset_id: value.asset_id,
                revision: None,
                generation: value.generation,
            },
            disk_cache: None,
            generate: Box::new(move || {
                generate_stroke_preview_compiled(&value.brush, value.asset_id, value.globals)
            }),
        })
    }
}

pub struct UntypedBrushPreview<'a> {
    engine_id: BrushEngineId,
    asset_id: UntypedAssetId,
    revision: u32,
    generation: u64,
    globals: &'a Globals,
}

impl<'a> UntypedBrushPreview<'a> {
    pub fn new(
        engine_id: BrushEngineId,
        asset_id: UntypedAssetId,
        revision: u32,
        globals: &'a Globals,
    ) -> Self {
        Self {
            engine_id,
            asset_id,
            revision,
            generation: 0,
            globals,
        }
    }

    pub fn generation(mut self, generation: u64) -> Self {
        self.generation = generation;
        self
    }
}

impl<'a, Message> From<UntypedBrushPreview<'a>> for Element<'a, Message, Theme, Renderer> {
    fn from(value: UntypedBrushPreview<'a>) -> Self {
        Element::new(Preview {
            key: PreviewKey {
                asset_id: Some(value.asset_id),
                revision: Some(value.revision),
                generation: value.generation,
            },
            disk_cache: Some(DiskCacheKey {
                asset_id: value.asset_id,
                revision: value.revision,
            }),
            generate: Box::new(move || {
                let prepare = || -> Result<_> {
                    let factory = value
                        .globals
                        .brush_engine_registry()
                        .get(&value.engine_id)?;
                    let engine =
                        factory.load_brush_from_assets(value.asset_id, value.globals.assets())?;
                    let brush = engine.compile_brush(value.globals)?;
                    Ok(generate_stroke_preview_compiled(
                        &brush,
                        Some(value.asset_id),
                        value.globals,
                    ))
                };
                let preview = prepare();
                async move { preview?.await }.boxed()
            }),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PreviewKey {
    asset_id: Option<UntypedAssetId>,
    revision: Option<u32>,
    generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DiskCacheKey {
    asset_id: UntypedAssetId,
    revision: u32,
}

enum PendingTask {
    CacheLookup {
        task: oneshot::Receiver<Option<Handle>>,
        abort: AbortHandle,
    },
    Generate {
        task: oneshot::Receiver<Result<Handle>>,
        abort: AbortHandle,
    },
}

struct Preview<'a> {
    key: PreviewKey,
    disk_cache: Option<DiskCacheKey>,
    generate: Box<dyn Fn() -> BoxFuture<'static, Result<RgbaImage>> + 'a>,
}

impl Preview<'_> {
    fn start_cache_lookup(&self, state: &mut State) {
        let Some(cache_key) = self.disk_cache else {
            self.start_generate(state);
            return;
        };

        let cache_dir = brush_preview_cache_dir();
        let (sender, receiver) = oneshot::channel();
        let (abort, registration) = AbortHandle::new_pair();

        Executor.spawn(async move {
            let _ = Abortable::new(
                async move {
                    let result = smol::unblock(move || {
                        read_cached_preview(&cache_dir, cache_key).map(|image| {
                            Handle::from_rgba(image.width(), image.height(), image.into_raw())
                        })
                    })
                    .await;
                    let _ = sender.send(result);
                },
                registration,
            )
            .await;
        });

        state.pending = Some(PendingTask::CacheLookup {
            task: receiver,
            abort,
        });
    }

    fn start_generate(&self, state: &mut State) {
        let future = (self.generate)();
        let cache_key = self.disk_cache;
        let (sender, receiver) = oneshot::channel();
        let (abort, registration) = AbortHandle::new_pair();

        Executor.spawn(async move {
            let _ = Abortable::new(
                async move {
                    let result = match future.await {
                        Ok(image) => {
                            let image = if let Some(cache_key) = cache_key {
                                let cache_dir = brush_preview_cache_dir();
                                smol::unblock(move || {
                                    if let Err(error) =
                                        write_cached_preview(&cache_dir, cache_key, &image)
                                    {
                                        tracing::warn!(
                                            "Failed to write brush preview cache for {} (rev {}): {error:#}",
                                            cache_key.asset_id,
                                            cache_key.revision,
                                        );
                                    }
                                    image
                                })
                                .await
                            } else {
                                image
                            };
                            Ok(Handle::from_rgba(image.width(), image.height(), image.into_raw()))
                        }
                        Err(error) => Err(error),
                    };
                    let _ = sender.send(result);
                },
                registration,
            )
            .await;
        });

        state.pending = Some(PendingTask::Generate {
            task: receiver,
            abort,
        });
    }
}

#[derive(Default)]
struct State {
    key: Option<PreviewKey>,
    pending: Option<PendingTask>,
    image: Option<Handle>,
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(abort) = &self.pending {
            match abort {
                PendingTask::CacheLookup { abort, .. } => abort.abort(),
                PendingTask::Generate { abort, .. } => abort.abort(),
            }
        }
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Preview<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _: &mut widget::Tree,
        _: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fill)
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        _: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if !layout.bounds().intersects(viewport) {
            return;
        }

        let state = tree.state.downcast_mut::<State>();
        if state.key != Some(self.key) {
            *state = State::default();
            state.key = Some(self.key);
            self.start_cache_lookup(state);
        }

        let mut cache_missed = false;
        match &mut state.pending {
            Some(PendingTask::CacheLookup { task, .. }) => match task.try_recv() {
                Ok(Some(Some(image))) => {
                    state.image = Some(image);
                    state.pending = None;
                    shell.request_redraw();
                }
                Ok(Some(None)) => {
                    state.pending = None;
                    cache_missed = true;
                }
                Ok(None) => {
                    shell.request_redraw_at(RedrawRequest::At(
                        Instant::now() + Duration::from_millis(16),
                    ));
                }
                Err(error) => {
                    tracing::warn!("Brush preview cache lookup task was canceled: {error}");
                    state.pending = None;
                }
            },
            Some(PendingTask::Generate { task, .. }) => match task.try_recv() {
                Ok(Some(result)) => {
                    match result {
                        Ok(image) => state.image = Some(image),
                        Err(error) => {
                            tracing::warn!("Failed to generate brush preview: {error:#}");
                        }
                    }
                    state.pending = None;
                    shell.request_redraw();
                }
                Ok(None) => shell.request_redraw_at(RedrawRequest::At(
                    Instant::now() + Duration::from_millis(16),
                )),
                Err(error) => {
                    tracing::warn!("Brush preview task was canceled: {error}");
                    state.pending = None;
                }
            },
            None => {}
        }

        if cache_missed {
            self.start_generate(state);
            shell.request_redraw_at(RedrawRequest::At(
                Instant::now() + Duration::from_millis(16),
            ));
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        if state.key != Some(self.key) {
            return;
        }
        if let Some(handle) = &state.image {
            let bounds = layout.bounds();
            let size = ContentFit::Contain.fit(
                Size::new(
                    CACHED_STROKE_PREVIEW_SIZE.0 as f32,
                    CACHED_STROKE_PREVIEW_SIZE.1 as f32,
                ),
                bounds.size(),
            );
            let image_bounds = Rectangle::new(
                Point::new(
                    bounds.center_x() - size.width / 2.0,
                    bounds.center_y() - size.height / 2.0,
                ),
                size,
            );
            if let Some(clip) = bounds.intersection(viewport) {
                renderer.draw_image(image::Image::new(handle.clone()), image_bounds, clip);
            }
        }
    }
}

const PREVIEW_CACHE_VERSION: u32 = 1;

pub fn brush_preview_cache_dir() -> PathBuf {
    lapiz_dirs::cache_dir().join("brush_previews")
}

fn preview_cache_path(cache_dir: &Path, key: DiskCacheKey) -> PathBuf {
    cache_dir.join(format!(
        "{}.rev{}.v{PREVIEW_CACHE_VERSION}.png",
        key.asset_id, key.revision
    ))
}

fn read_cached_preview(cache_dir: &Path, key: DiskCacheKey) -> Option<RgbaImage> {
    let path = preview_cache_path(cache_dir, key);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => {
            tracing::warn!(
                "Failed to read brush preview cache {}: {error:#}",
                path.display()
            );
            return None;
        }
    };

    let image = match load_from_memory_with_format(&bytes, ImageFormat::Png) {
        Ok(image) => image.into_rgba8(),
        Err(error) => {
            tracing::warn!(
                "Failed to decode brush preview cache {}: {error:#}",
                path.display()
            );
            return None;
        }
    };

    if image.dimensions() != CACHED_STROKE_PREVIEW_SIZE {
        tracing::warn!(
            "Ignoring brush preview cache {} with unexpected dimensions {:?}",
            path.display(),
            image.dimensions()
        );
        return None;
    }

    Some(image)
}

fn write_cached_preview(cache_dir: &Path, key: DiskCacheKey, image: &RgbaImage) -> Result<()> {
    fs::create_dir_all(cache_dir)?;
    let path = preview_cache_path(cache_dir, key);
    let mut temp = NamedTempFile::new_in(cache_dir)?;
    image.write_to(temp.as_file_mut(), ImageFormat::Png)?;
    temp.persist(&path)?;
    Ok(())
}
