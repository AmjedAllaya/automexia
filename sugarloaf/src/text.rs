// Copyright (c) 2023-present, Raphael Amorim.
//
// This source code is licensed under the MIT license found in the
// LICENSE file in the root directory of this source tree.

use crate::font::FontLibrary;
use rustc_hash::FxHashMap;
use std::sync::Arc;
use swash::text::{Codepoint, Script};
use unicode_segmentation::UnicodeSegmentation;

mod shape_cache;
use shape_cache::{ShapeCache, ShapeKey};

fn strong_script(script: Script) -> bool {
    !matches!(script, Script::Common | Script::Inherited | Script::Unknown)
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;

// `pos` is **pixel-space top-left** of the glyph's text bounding box.
// `bearings.x` shifts it right to the glyph bitmap's left edge;
// `bearings.y` shifts it down to the bitmap top. The vertex shader
// writes: `out_px = pos + bearings + quad_corner * glyph_size`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct TextInstance {
    pub pos: [f32; 2],
    pub glyph_pos: [u32; 2],
    pub glyph_size: [u32; 2],
    pub bearings: [i16; 2],
    pub color: [u8; 4],
    // `0` = grayscale atlas; `1` = color atlas.
    pub atlas: u8,
    // Index of the atlas page this glyph lives in. Used host-side by
    // the Vulkan overlay to bucket instances per (kind, page) and
    // bind the right page's descriptor set per draw; other backends
    // use a single texture and leave this at 0.
    pub page: u8,
    pub _pad: [u8; 2],
}

// 36 bytes (4-aligned). f32 pos (vs grid's u16 grid_pos) adds 4 bytes.
const _: () = assert!(std::mem::size_of::<TextInstance>() == 36);

#[derive(Clone, Copy, Debug)]
pub struct DrawOpts {
    /// Prepared overlay face; missing glyphs retain the normal fallback policy.
    pub preferred_font_id: Option<usize>,
    // unscaled font size. Text multiplies by its
    // stored `scale_factor` internally before shaping / rasterizing.
    pub font_size: f32,
    // non-premultiplied RGBA. Shader premultiplies.
    pub color: [u8; 4],
    pub bold: bool,
    pub italic: bool,
    // if doesn't have, should use primary font.
    pub font_id: Option<usize>,
}

/// A grapheme's UTF-8 byte start and original terminal-cell column.
#[derive(Clone, Copy, Debug)]
pub struct TextCellAnchor {
    pub byte_offset: usize,
    pub column: usize,
}

/// Fixed logical-pixel cell geometry supplied by the terminal presentation.
#[derive(Clone, Copy, Debug)]
pub struct TextCellLayout<'a> {
    pub cell_width: f32,
    pub anchors: &'a [TextCellAnchor],
}

impl Default for DrawOpts {
    fn default() -> Self {
        Self {
            font_size: 14.0,
            color: [255, 255, 255, 255],
            bold: false,
            italic: false,
            font_id: None,
            preferred_font_id: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ShapedGlyph {
    id: u16,
    x: f32,
    y: f32,
    advance: f32,
    cluster: u32,
}

#[derive(Debug)]
#[allow(unused, reason = "only the macOS renderer reads is_color")]
struct ShapedRun {
    font_id: u32,
    size_u16: u16,
    synthetic_bold: bool,
    synthetic_italic: bool,
    /// Bitmap format belongs to the final selected font, including overrides.
    is_color: bool,
    /// `wght` axis value to apply when rasterizing this run's glyphs
    /// (variable-font fallback faces only). On macOS the variation is
    /// already baked into the CTFont handle, so this stays unused.
    #[cfg(not(target_os = "macos"))]
    wght_variation: Option<f32>,
    ascent_px: i16,
    glyphs: Vec<ShapedGlyph>,
}

#[cfg(target_os = "macos")]
struct TextMetalState {
    device: metal::Device,
    command_queue: metal::CommandQueue,
    atlas_grayscale: crate::grid::metal::MetalGlyphAtlas,
    atlas_color: crate::grid::metal::MetalGlyphAtlas,
    pipeline: metal::RenderPipelineState,
    instance_buffers: Vec<metal::Buffer>,
    instance_capacities: Vec<usize>,
}

#[cfg(all(feature = "wgpu", not(target_os = "macos")))]
struct TextWgpuState {
    device: wgpu::Device,
    queue: wgpu::Queue,
    atlas_grayscale: crate::grid::webgpu::WgpuGlyphAtlas,
    atlas_color: crate::grid::webgpu::WgpuGlyphAtlas,
    uniform_buffer: wgpu::Buffer,
    uniform_bind_group: wgpu::BindGroup,
    atlas_bind_group: wgpu::BindGroup,
    #[allow(
        dead_code,
        reason = "kept for recreating the atlas bind group when the atlas grows"
    )]
    atlas_bind_group_layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
}

struct TextCpuState {
    atlas_grayscale: crate::grid::cpu::CpuGridAtlas,
    atlas_color: crate::grid::cpu::CpuGridAtlas,
}

#[cfg(target_os = "linux")]
struct TextVulkanState {
    shared: std::sync::Arc<crate::context::vulkan::VkShared>,
    atlas_grayscale: crate::grid::vulkan::VulkanGlyphAtlas,
    atlas_color: crate::grid::vulkan::VulkanGlyphAtlas,
    sampler: ash::vk::Sampler,
    uniform_buffers:
        [crate::context::vulkan::VulkanBuffer; crate::context::vulkan::FRAMES_IN_FLIGHT],
    instance_buffers: [Option<crate::context::vulkan::VulkanBuffer>;
        crate::context::vulkan::FRAMES_IN_FLIGHT],
    instance_capacity: [usize; crate::context::vulkan::FRAMES_IN_FLIGHT],
    descriptor_pool: ash::vk::DescriptorPool,
    modal_instance_buffers: [Option<crate::context::vulkan::VulkanBuffer>;
        crate::context::vulkan::FRAMES_IN_FLIGHT],
    modal_instance_capacity: [usize; crate::context::vulkan::FRAMES_IN_FLIGHT],
    uniform_descriptor_set_layout: ash::vk::DescriptorSetLayout,
    atlas_descriptor_set_layout: ash::vk::DescriptorSetLayout,
    uniform_descriptor_sets:
        [ash::vk::DescriptorSet; crate::context::vulkan::FRAMES_IN_FLIGHT],

    pipeline_layout: ash::vk::PipelineLayout,
    pipeline: ash::vk::Pipeline,
}

pub struct Text {
    instances: Vec<TextInstance>,
    modal_instances: Vec<TextInstance>,
    modal_start: usize,
    recording_modal: bool,
    scale_factor: f32,
    font_library: FontLibrary,
    font_resolve: FxHashMap<(char, u8), (u32, bool)>,
    // At most four style results, invalidated with the font library. ASCII
    // labels can use the existing shape cache without segmenting every redraw.
    ascii_faces: [Option<Option<u32>>; 4],
    // At most the 17 prepared overlay families times four style faces.
    preferred_ascii_faces: FxHashMap<usize, bool>,
    synthesis_cache: FxHashMap<u32, (bool, bool, bool)>,
    #[cfg(not(target_os = "macos"))]
    wght_variation_cache: FxHashMap<u32, Option<f32>>,
    ascent_cache: FxHashMap<(u32, u16), i16>,
    shape_cache: ShapeCache,

    #[cfg(target_os = "macos")]
    handle_cache: FxHashMap<u32, crate::font::macos::FontHandle>,
    #[cfg(target_os = "macos")]
    metal: Option<TextMetalState>,

    #[cfg(not(target_os = "macos"))]
    shape_ctx: swash::shape::ShapeContext,
    #[cfg(not(target_os = "macos"))]
    scale_ctx: swash::scale::ScaleContext,
    #[cfg(not(target_os = "macos"))]
    font_data_cache: FxHashMap<u32, (crate::font::SharedData, u32, swash::CacheKey)>,
    #[cfg(all(feature = "wgpu", not(target_os = "macos")))]
    wgpu: Option<TextWgpuState>,
    #[cfg(target_os = "linux")]
    vulkan: Option<TextVulkanState>,
    cpu: Option<TextCpuState>,
}

impl Text {
    pub fn new(font_library: &FontLibrary) -> Self {
        Self {
            instances: Vec::new(),
            modal_instances: Vec::new(),
            modal_start: 0,
            recording_modal: false,
            scale_factor: 1.0,
            font_library: font_library.clone(),
            font_resolve: FxHashMap::default(),
            ascii_faces: [None; 4],
            preferred_ascii_faces: FxHashMap::default(),
            synthesis_cache: FxHashMap::default(),
            #[cfg(not(target_os = "macos"))]
            wght_variation_cache: FxHashMap::default(),
            ascent_cache: FxHashMap::default(),
            shape_cache: ShapeCache::default(),
            #[cfg(target_os = "macos")]
            handle_cache: FxHashMap::default(),
            #[cfg(target_os = "macos")]
            metal: None,
            #[cfg(not(target_os = "macos"))]
            shape_ctx: swash::shape::ShapeContext::new(),
            #[cfg(not(target_os = "macos"))]
            scale_ctx: swash::scale::ScaleContext::new(),
            #[cfg(not(target_os = "macos"))]
            font_data_cache: FxHashMap::default(),
            #[cfg(all(feature = "wgpu", not(target_os = "macos")))]
            wgpu: None,
            #[cfg(target_os = "linux")]
            vulkan: None,
            cpu: None,
        }
    }

    /// Replace an already prepared font library and invalidate every value
    /// derived from its slot identities. Queued labels are discarded; callers
    /// must record a new frame. Backend resources and display scale are retained.
    pub fn update_font(&mut self, font_library: &FontLibrary) {
        self.clear();
        self.font_library = font_library.clone();
        self.font_resolve.clear();
        self.ascii_faces = [None; 4];
        self.preferred_ascii_faces.clear();
        self.synthesis_cache.clear();
        self.ascent_cache.clear();
        self.shape_cache = ShapeCache::default();
        #[cfg(target_os = "macos")]
        self.handle_cache.clear();
        #[cfg(not(target_os = "macos"))]
        {
            self.wght_variation_cache.clear();
            self.font_data_cache.clear();
            self.shape_ctx = swash::shape::ShapeContext::new();
            self.scale_ctx = swash::scale::ScaleContext::new();
        }

        // Clear identities, not backend objects: recreating textures or buffers
        // here would discard allocations and interfere with their submission owner.
        if let Some(state) = &mut self.cpu {
            state.atlas_grayscale.clear();
            state.atlas_color.clear();
        }
        #[cfg(target_os = "macos")]
        if let Some(state) = &mut self.metal {
            state.atlas_grayscale.clear();
            state.atlas_color.clear();
        }
        #[cfg(all(feature = "wgpu", not(target_os = "macos")))]
        if let Some(state) = &mut self.wgpu {
            state.atlas_grayscale.clear();
            state.atlas_color.clear();
        }
        #[cfg(target_os = "linux")]
        if let Some(state) = &mut self.vulkan {
            state.atlas_grayscale.clear();
            state.atlas_color.clear();
        }
    }

    /// Idempotent CPU-state init. Call once before the first
    /// `draw()` on the CPU backend; subsequent calls are no-ops.
    pub fn init_cpu(&mut self) {
        if self.cpu.is_some() {
            return;
        }
        self.cpu = Some(TextCpuState {
            atlas_grayscale: crate::grid::cpu::CpuGridAtlas::new_grayscale(),
            atlas_color: crate::grid::cpu::CpuGridAtlas::new_color(),
        });
    }

    /// Update the scale factor used to convert caller-supplied
    /// logical coords / font sizes to device pixels.
    #[inline]
    pub fn set_scale_factor(&mut self, scale: f32) {
        self.scale_factor = scale.max(1.0);
    }

    #[inline]
    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }

    #[inline]
    pub fn clear(&mut self) {
        self.instances.clear();
        self.modal_instances.clear();
        self.modal_start = 0;
        self.recording_modal = false;
    }

    #[inline]
    pub fn instances(&self) -> &[TextInstance] {
        &self.instances
    }

    /// Route subsequent immediate-mode labels to the dedicated modal
    /// phase. Modal labels stay separate until frame finalization so a
    /// later base-UI producer cannot accidentally paint above a dialog.
    #[inline]
    pub fn begin_modal_layer(&mut self) {
        self.recording_modal = true;
    }

    /// Retire covered labels along with their modal geometry. Merely painting
    /// an opaque card later cannot cover labels in the same text pass.
    #[inline]
    pub(crate) fn replace_modal_layer(&mut self) {
        self.modal_instances.clear();
        self.begin_modal_layer();
    }

    #[inline]
    pub fn end_modal_layer(&mut self) {
        self.recording_modal = false;
    }

    /// Append modal instances after every base label and freeze the phase
    /// boundary for this frame. Called once before backend upload.
    #[inline]
    pub(crate) fn finalize_modal_layer(&mut self) {
        self.modal_start = self.instances.len();
        self.instances.append(&mut self.modal_instances);
        self.recording_modal = false;
    }

    #[inline]
    pub(crate) fn base_instance_count(&self) -> usize {
        self.modal_start.min(self.instances.len())
    }

    #[inline]
    #[cfg(feature = "wgpu")]
    pub(crate) fn modal_instance_count(&self) -> usize {
        self.instances
            .len()
            .saturating_sub(self.base_instance_count())
    }
    /// Draw `text` at logical top-left `(x, y)` with `opts`. Returns
    /// rendered width in **logical** pixels.
    pub fn draw(&mut self, x: f32, y: f32, text: &str, opts: &DrawOpts) -> f32 {
        self.draw_label(x, y, text, opts, |_, _| opts.color)
    }

    /// Draw a label with the same shaping and logical advance as [`Self::draw`].
    /// `color_at` receives a glyph cluster's UTF-8 byte offset in `text`.
    /// Offsets can repeat or arrive in visual order. Color fonts keep their ink.
    pub fn draw_colored(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        opts: &DrawOpts,
        mut color_at: impl FnMut(usize) -> [u8; 4],
    ) -> f32 {
        self.draw_label(x, y, text, opts, |byte_start, cluster| {
            byte_start
                .checked_add(cluster)
                .filter(|&byte| byte < text.len() && text.is_char_boundary(byte))
                .map_or(opts.color, &mut color_at)
        })
    }

    fn draw_label(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        opts: &DrawOpts,
        mut color_at: impl FnMut(usize, usize) -> [u8; 4],
    ) -> f32 {
        let runs = self.shape_label(text, opts);
        let mut advance = 0.0;
        // Fallback faces share the primary run's baseline, not their tops.
        let ascent = runs
            .first()
            .map_or(0.0, |(_, run)| f32::from(run.ascent_px) / self.scale_factor);
        for (byte_start, shaped) in runs {
            self.emit_instances(
                x + advance,
                y + ascent - f32::from(shaped.ascent_px) / self.scale_factor,
                &shaped,
                |cluster| color_at(byte_start, cluster),
            );
            advance += shaped_width(&shaped) / self.scale_factor;
        }
        advance
    }

    /// Draw a label within logical-pixel cell bounds. Atlas ownership and
    /// shaping remain shared with ordinary immediate-mode text.
    pub fn draw_clipped(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        opts: &DrawOpts,
        clip: [f32; 4],
    ) -> f32 {
        let Some(bounds) = self.clip_bounds(x, y, clip) else {
            return 0.0;
        };
        let start = self.active_instance_count();
        let advance = self.draw(x, y, text, opts);
        self.clip_instances(start, bounds);
        advance
    }

    /// Shape adjacent text together while anchoring each returned cluster to
    /// its original terminal-cell column. Anchors must start at byte zero and
    /// have increasing UTF-8 boundaries and nondecreasing columns. Font fallback
    /// splits runs; natural font advances never accumulate between anchors.
    /// Invalid geometry or anchor maps emit no glyphs.
    pub fn draw_cells_clipped(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        opts: &DrawOpts,
        layout: TextCellLayout<'_>,
        clip: [f32; 4],
    ) {
        self.draw_cells_anchored([x, y], text, opts, layout, clip, false);
    }

    /// Draw fixed-cell text on the caller's canonical terminal baseline.
    /// Each fallback run retains its own ascent, while sharing that baseline.
    pub fn draw_cells_baseline_clipped(
        &mut self,
        x: f32,
        baseline: f32,
        text: &str,
        opts: &DrawOpts,
        layout: TextCellLayout<'_>,
        clip: [f32; 4],
    ) {
        self.draw_cells_anchored([x, baseline], text, opts, layout, clip, true);
    }

    fn draw_cells_anchored(
        &mut self,
        [x, y]: [f32; 2],
        text: &str,
        opts: &DrawOpts,
        layout: TextCellLayout<'_>,
        clip: [f32; 4],
        baseline: bool,
    ) {
        let Some(bounds) = self.clip_bounds(x, y, clip) else {
            return;
        };
        let anchors = layout.anchors;
        if text.is_empty()
            || anchors.first().is_none_or(|a| a.byte_offset != 0)
            || !(layout.cell_width * self.scale_factor).is_finite()
            || layout.cell_width <= 0.0
            || !(opts.font_size * self.scale_factor).is_finite()
            || opts.font_size <= 0.0
            || anchors.iter().any(|a| {
                a.byte_offset >= text.len()
                    || !text.is_char_boundary(a.byte_offset)
                    || !((x + a.column as f32 * layout.cell_width) * self.scale_factor)
                        .is_finite()
            })
            || anchors.windows(2).any(|a| {
                a[0].byte_offset >= a[1].byte_offset || a[0].column > a[1].column
            })
        {
            return;
        }
        let start = self.active_instance_count();
        let mut first = 0;
        while first < anchors.len() {
            // The complete anchor map was validated before any emission.
            let Some(ch) = text[anchors[first].byte_offset..].chars().next() else {
                break;
            };
            let font_id = self.resolve_font_id(ch, opts);
            let mut script = ch.script();
            let mut end = first + 1;
            while end < anchors.len() {
                let Some(ch) = text[anchors[end].byte_offset..].chars().next() else {
                    break;
                };
                if self.resolve_font_id(ch, opts) != font_id
                    || (strong_script(script)
                        && strong_script(ch.script())
                        && ch.script() != script)
                {
                    break;
                }
                if strong_script(ch.script()) {
                    script = ch.script();
                }
                end += 1;
            }
            let byte_start = anchors[first].byte_offset;
            let byte_end = anchors.get(end).map_or(text.len(), |a| a.byte_offset);
            let run_opts = DrawOpts {
                font_id: Some(font_id as usize),
                ..*opts
            };
            if let Some(run) = self.shape_for(&text[byte_start..byte_end], &run_opts) {
                self.emit_cell_instances(
                    [
                        x,
                        if baseline {
                            y - f32::from(run.ascent_px) / self.scale_factor
                        } else {
                            y
                        },
                    ],
                    &run,
                    opts,
                    layout.cell_width,
                    &anchors[first..end],
                    byte_start,
                );
            }
            first = end;
        }
        self.clip_instances(start, bounds);
    }

    fn active_instance_count(&self) -> usize {
        if self.recording_modal {
            self.modal_instances.len()
        } else {
            self.instances.len()
        }
    }

    fn clip_bounds(&self, x: f32, y: f32, clip: [f32; 4]) -> Option<[f32; 4]> {
        let [left, top, width, height] = clip;
        let scale = self.scale_factor;
        let bounds = [
            left * scale,
            top * scale,
            (left + width) * scale,
            (top + height) * scale,
        ];
        if ![x * scale, y * scale, width, height]
            .iter()
            .chain(bounds.iter())
            .all(|v| v.is_finite())
            || width <= 0.0
            || height <= 0.0
        {
            return None;
        }
        Some(bounds)
    }

    fn clip_instances(&mut self, start: usize, bounds: [f32; 4]) {
        let instances = if self.recording_modal {
            &mut self.modal_instances
        } else {
            &mut self.instances
        };
        let mut write = start;
        for read in start..instances.len() {
            let mut glyph = instances[read];
            let mut visible = true;
            for axis in 0..2 {
                let origin = glyph.pos[axis] + glyph.bearings[axis] as f32;
                let size = glyph.glyph_size[axis];
                if !origin.is_finite() {
                    visible = false;
                    break;
                }
                // Clip in whole atlas texels, rounding inward. Every backend
                // consumes the same cropped quad and texture coordinates.
                let before =
                    (bounds[axis] - origin).ceil().max(0.0).min(size as f32) as u32;
                let after = (origin + size as f32 - bounds[axis + 2])
                    .ceil()
                    .max(0.0)
                    .min(size as f32) as u32;
                let Some(remaining) = size
                    .checked_sub(before)
                    .and_then(|n| n.checked_sub(after))
                    .filter(|n| *n > 0)
                else {
                    visible = false;
                    break;
                };
                let Some(atlas) = glyph.glyph_pos[axis].checked_add(before) else {
                    visible = false;
                    break;
                };
                glyph.pos[axis] = origin + before as f32;
                glyph.bearings[axis] = 0;
                glyph.glyph_pos[axis] = atlas;
                glyph.glyph_size[axis] = remaining;
            }
            if visible {
                instances[write] = glyph;
                write += 1;
            }
        }
        instances.truncate(write);
    }

    /// Measure `text` under `opts` without recording a draw. Returns
    /// logical-pixel width.
    pub fn measure(&mut self, text: &str, opts: &DrawOpts) -> f32 {
        self.shape_label(text, opts)
            .iter()
            .map(|(_, run)| shaped_width(run) / self.scale_factor)
            .sum()
    }

    /// Free-flowing labels need the same fallback policy as terminal cells.
    /// Keep combining and ZWJ sequences together while grouping adjacent
    /// graphemes with the same face/script for contextual shaping.
    fn shape_label(
        &mut self,
        text: &str,
        opts: &DrawOpts,
    ) -> smallvec::SmallVec<[(usize, Arc<ShapedRun>); 4]> {
        let mut result = smallvec::SmallVec::new();
        if text.is_empty() {
            return result;
        }
        if text.bytes().all(|byte| (0x20..=0x7e).contains(&byte)) {
            if let Some(font) = opts.font_id.map(|id| id as u32).or_else(|| {
                match opts.preferred_font_id {
                    Some(id) => self.preferred_ascii_face(id).then_some(id as u32),
                    None => self.homogeneous_ascii_face(opts),
                }
            }) {
                let run_opts = DrawOpts {
                    font_id: Some(font as usize),
                    ..*opts
                };
                if let Some(run) = self.shape_for(text, &run_opts) {
                    result.push((0, run));
                }
                return result;
            }
        }
        let mut start = 0;
        let mut current: Option<(u32, Script)> = None;
        for (offset, cluster) in text.grapheme_indices(true) {
            let Some(first) = cluster.chars().next() else {
                continue;
            };
            let font = self.resolve_font_id(first, opts);
            let script = cluster
                .chars()
                .map(Codepoint::script)
                .find(|script| strong_script(*script))
                .unwrap_or(Script::Common);
            if let Some((prior_font, prior_script)) = current {
                if font != prior_font
                    || (strong_script(script)
                        && strong_script(prior_script)
                        && script != prior_script)
                {
                    let run_opts = DrawOpts {
                        font_id: Some(prior_font as usize),
                        ..*opts
                    };
                    if let Some(run) = self.shape_for(&text[start..offset], &run_opts) {
                        result.push((start, run));
                    }
                    start = offset;
                    current = Some((font, script));
                } else if strong_script(script) {
                    current = Some((font, script));
                }
            } else {
                current = Some((font, script));
            }
        }
        if let Some((font, _)) = current {
            let run_opts = DrawOpts {
                font_id: Some(font as usize),
                ..*opts
            };
            if let Some(run) = self.shape_for(&text[start..], &run_opts) {
                result.push((start, run));
            }
        }
        result
    }

    fn preferred_ascii_face(&mut self, id: usize) -> bool {
        if let Some(covered) = self.preferred_ascii_faces.get(&id) {
            return *covered;
        }
        let library = self.font_library.inner.read();
        let covered = (0x20u8..=0x7e).all(|byte| {
            crate::font::prepared_font_has_char(&library, id, char::from(byte))
        });
        if self.preferred_ascii_faces.len() < 68 {
            self.preferred_ascii_faces.insert(id, covered);
        }
        covered
    }

    fn homogeneous_ascii_face(&mut self, opts: &DrawOpts) -> Option<u32> {
        use crate::{Attributes, SpanStyle, Stretch, Style as FontStyle, Weight};
        let style = usize::from(opts.bold) | (usize::from(opts.italic) << 1);
        if let Some(face) = self.ascii_faces[style] {
            return face;
        }
        let attrs = SpanStyle {
            font_attrs: Attributes::new(
                Stretch::NORMAL,
                if opts.bold {
                    Weight::BOLD
                } else {
                    Weight::NORMAL
                },
                if opts.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                },
            ),
            ..SpanStyle::default()
        };
        // Strict lookup only inspects prepared fonts and symbol maps. Missing
        // coverage falls back to normal segmentation, without OS font discovery.
        let library = self.font_library.inner.read();
        let first = library
            .find_best_font_match_strict(' ', &attrs, None)
            .map(|(id, _)| id as u32);
        let face = first.filter(|first| {
            (0x21u8..=0x7e).all(|byte| {
                library
                    .find_best_font_match_strict(char::from(byte), &attrs, None)
                    .is_some_and(|(id, _)| id as u32 == *first)
            })
        });
        self.ascii_faces[style] = Some(face);
        face
    }

    /// Lookup only: families are loaded before settings publication.
    pub fn ui_font_id(
        &self,
        family: Option<&str>,
        bold: bool,
        italic: bool,
    ) -> Option<usize> {
        let library = self.font_library.inner.read();
        library
            .ui_families
            .get(family?)
            .map(|ids| ids[usize::from(bold) + 2 * usize::from(italic)])
    }

    fn resolve_font_id(&mut self, first_ch: char, opts: &DrawOpts) -> u32 {
        use crate::{Attributes, SpanStyle, Stretch, Style as FontStyle, Weight};
        if let Some(id) = opts.font_id {
            return id as u32;
        }
        if let Some(id) = opts.preferred_font_id {
            let library = self.font_library.inner.read();
            if crate::font::prepared_font_has_char(&library, id, first_ch) {
                return id as u32;
            }
        }
        let style_flags =
            (if opts.bold { 1u8 } else { 0 }) | (if opts.italic { 2u8 } else { 0 });
        let (font_id, _) = match self.font_resolve.entry((first_ch, style_flags)) {
            std::collections::hash_map::Entry::Occupied(e) => *e.get(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let mut ss = SpanStyle::default();
                let weight = if opts.bold {
                    Weight::BOLD
                } else {
                    Weight::NORMAL
                };
                let fstyle = if opts.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                };
                ss.font_attrs = Attributes::new(Stretch::NORMAL, weight, fstyle);
                let resolved =
                    self.font_library.resolve_font_for_char(first_ch, &ss, None);
                let v = (resolved.0 as u32, resolved.1);
                e.insert(v);
                v
            }
        };
        font_id
    }

    fn shape_for(&mut self, text: &str, opts: &DrawOpts) -> Option<Arc<ShapedRun>> {
        let first_ch = text.chars().next()?;
        let font_id = self.resolve_font_id(first_ch, opts);
        let scaled = opts.font_size * self.scale_factor;
        let size_u16 = scaled.round().clamp(1.0, u16::MAX as f32) as u16;
        let style_flags =
            (if opts.bold { 1u8 } else { 0 }) | (if opts.italic { 2u8 } else { 0 });

        let key = ShapeKey {
            font_id,
            size: size_u16,
            style_flags,
        };
        if let Some(entry) = self.shape_cache.get(key, text) {
            return Some(entry);
        }

        let (synthetic_bold, synthetic_italic, is_color) =
            match self.synthesis_cache.entry(font_id) {
                std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let lib = self.font_library.inner.read();
                    let fd = lib.get(&(font_id as usize));
                    *e.insert((fd.should_embolden, fd.should_italicize, fd.is_emoji))
                }
            };

        #[cfg(target_os = "macos")]
        let (glyphs, ascent_px) = {
            let handle = match self.handle_cache.entry(font_id) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut().clone(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let h = self.font_library.ct_font(font_id as usize)?;
                    e.insert(h.clone());
                    h
                }
            };
            let ascent_px =
                *self
                    .ascent_cache
                    .entry((font_id, size_u16))
                    .or_insert_with(|| {
                        let m =
                            crate::font::macos::font_metrics(&handle, size_u16 as f32);
                        m.ascent.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
                    });
            let ct_glyphs =
                crate::font::macos::shape_text(&handle, text, size_u16 as f32);
            let glyphs: Vec<ShapedGlyph> = ct_glyphs
                .iter()
                .map(|g| ShapedGlyph {
                    id: g.id,
                    x: g.x,
                    y: g.y,
                    advance: g.advance,
                    cluster: g.cluster,
                })
                .collect();
            (glyphs, ascent_px)
        };

        #[cfg(not(target_os = "macos"))]
        let (glyphs, ascent_px, wght_variation) = {
            use swash::FontRef;
            use swash::Setting;

            // Pull (or cache) the font bytes + offset + key once per
            // font_id to avoid the RwLock read-lock per shape.
            let font_entry = self.font_data_cache.entry(font_id).or_insert_with(|| {
                let lib = self.font_library.inner.read();
                lib.get_data(&(font_id as usize)).expect(
                    "font id resolved but get_data returned None — cache invariant",
                )
            });
            let font_ref = FontRef {
                data: font_entry.0.as_ref(),
                offset: font_entry.1,
                key: font_entry.2,
            };

            // `wght` axis value to apply to the face (variable-font
            // fallback slots only — `None` for normal fonts).
            let wght = match self.wght_variation_cache.entry(font_id) {
                std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let lib = self.font_library.inner.read();
                    let v = lib.get(&(font_id as usize)).wght_variation;
                    *e.insert(v)
                }
            };
            // wght axis tag as a swash u32 Tag — 'w','g','h','t' big-endian.
            const WGHT_TAG: swash::Tag = u32::from_be_bytes(*b"wght");
            let wght_var = wght.map(|v| Setting {
                tag: WGHT_TAG,
                value: v,
            });
            let var_slice: &[Setting<f32>] = match wght_var {
                Some(ref s) => std::slice::from_ref(s),
                None => &[],
            };

            // Ascent — via swash metrics scaled to device-px size.
            // `metrics` wants normalized variation coords (`&[i16]`),
            // not `&[Setting<f32>]`. Variations barely affect vertical
            // metrics in practice, so pass `&[]` here — same pattern
            // every other `metrics()` call in the crate uses.
            let ascent_px =
                *self
                    .ascent_cache
                    .entry((font_id, size_u16))
                    .or_insert_with(|| {
                        let m = font_ref.metrics(&[]).scale(size_u16 as f32);
                        m.ascent.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
                    });

            let ignored = crate::font::emoji_ignorable_glyphs(font_ref, text, is_color);
            // Shape with swash. Flatten clusters to a Vec<ShapedGlyph>
            // with UTF-8 byte offset as `cluster`.
            let mut shaper = self
                .shape_ctx
                .builder(font_ref)
                .script(
                    text.chars()
                        .map(Codepoint::script)
                        .find(|script| strong_script(*script))
                        .unwrap_or(Script::Common),
                )
                .retain_ignorables(ignored.is_some())
                .size(size_u16 as f32)
                .variations(var_slice.iter().copied())
                .build();
            shaper.add_str(text);
            let mut glyphs: Vec<ShapedGlyph> = Vec::new();
            shaper.shape_with(|cluster| {
                let byte_offset = cluster.source.start;
                for g in cluster.glyphs {
                    if ignored.as_ref().is_some_and(|ids| ids.contains(&g.id)) {
                        continue;
                    }
                    glyphs.push(ShapedGlyph {
                        id: g.id,
                        x: g.x,
                        y: g.y,
                        advance: g.advance,
                        cluster: byte_offset,
                    });
                }
            });
            (glyphs, ascent_px, wght)
        };

        let run = Arc::new(ShapedRun {
            font_id,
            size_u16,
            synthetic_bold,
            synthetic_italic,
            is_color,
            #[cfg(not(target_os = "macos"))]
            wght_variation,
            ascent_px,
            glyphs,
        });
        self.shape_cache.insert(key, text, Arc::clone(&run));
        Some(run)
    }

    //  Emit pipeline — rasterize + push TextInstance

    fn emit_instances(
        &mut self,
        x: f32,
        y: f32,
        run: &ShapedRun,
        mut color_at: impl FnMut(usize) -> [u8; 4],
    ) {
        let scale = self.scale_factor;
        let mut pen_x = x * scale;
        let py = y * scale;
        for glyph in &run.glyphs {
            let color = color_at(glyph.cluster as usize);
            if self.emit_glyph(run, glyph.id, [pen_x + glyph.x, py - glyph.y], color) {
                pen_x += glyph.advance;
            }
        }
    }

    fn emit_cell_instances(
        &mut self,
        origin: [f32; 2],
        run: &ShapedRun,
        opts: &DrawOpts,
        cell_width: f32,
        anchors: &[TextCellAnchor],
        byte_start: usize,
    ) {
        let scale = self.scale_factor;
        let mut previous = None;
        let mut local_pen = 0.0;
        for glyph in &run.glyphs {
            let Some(byte) = byte_start.checked_add(glyph.cluster as usize) else {
                continue;
            };
            // CoreText and Swash Text adapters both expose UTF-8 clusters.
            // Binary lookup also handles decreasing clusters from reordered text.
            let index = anchors
                .partition_point(|a| a.byte_offset <= byte)
                .saturating_sub(1);
            let Some(anchor) = anchors.get(index) else {
                continue;
            };
            if previous != Some(index) {
                local_pen = 0.0;
                previous = Some(index);
            }
            let pos = [
                (origin[0] + anchor.column as f32 * cell_width) * scale
                    + local_pen
                    + glyph.x,
                origin[1] * scale - glyph.y,
            ];
            if self.emit_glyph(run, glyph.id, pos, opts.color) {
                local_pen += glyph.advance;
            }
        }
    }

    fn emit_glyph(
        &mut self,
        run: &ShapedRun,
        glyph_id: u16,
        pos: [f32; 2],
        color: [u8; 4],
    ) -> bool {
        let Some((slot, is_color)) = self.rasterize_slot(run, glyph_id) else {
            return false;
        };
        if slot.w == 0 || slot.h == 0 {
            return true;
        }
        let target = if self.recording_modal {
            &mut self.modal_instances
        } else {
            &mut self.instances
        };
        target.push(TextInstance {
            // Atlas glyphs are whole-pixel bitmaps. Keep their geometry on
            // physical pixel boundaries so GPU interpolation cannot sample a
            // neighbouring texel. Round the ink origin as the terminal grid does;
            // shaped advances retain their full precision.
            pos: [
                (pos[0] + f32::from(slot.bearing_x)).round() - f32::from(slot.bearing_x),
                (pos[1] + f32::from(slot.bearing_y)).round() - f32::from(slot.bearing_y),
            ],
            glyph_pos: [slot.x as u32, slot.y as u32],
            glyph_size: [slot.w as u32, slot.h as u32],
            bearings: [slot.bearing_x, slot.bearing_y],
            color: if is_color {
                [255, 255, 255, 255]
            } else {
                color
            },
            atlas: u8::from(is_color),
            page: slot.page,
            _pad: [0; 2],
        });
        true
    }

    /// Lookup or rasterize-and-insert a glyph. Returns
    /// `(x, y, w, h, bearing_x, bearing_y, is_color)` from the atlas
    /// slot. Per-OS rasterize path; shared slot shape.
    #[allow(clippy::type_complexity)]
    fn rasterize_slot(
        &mut self,
        run: &ShapedRun,
        glyph_id: u16,
    ) -> Option<(crate::grid::atlas::AtlasSlot, bool)> {
        let key = crate::grid::GlyphKey {
            font_id: run.font_id,
            glyph_id: glyph_id as u32,
            // Text owns its own atlases and rasterizes at whole-pixel sizes.
            // A quarter-pixel request bucket can alias two different rasters.
            size_bucket: run.size_u16,
        };

        // CPU path takes precedence whenever it's initialized
        // The CPU atlases are RAM-resident; the GPU branches below
        // would either fail (no Metal/Vulkan/Wgpu state) or pointlessly
        // upload to a GPU we won't read from.
        if self.cpu.is_some() {
            return self.rasterize_slot_cpu(run, glyph_id, key);
        }

        // macOS (CoreText → MetalGlyphAtlas)
        #[cfg(target_os = "macos")]
        {
            let state = self.metal.as_mut()?;

            if let Some(s) = state.atlas_grayscale.lookup(key) {
                return Some((s, false));
            }
            if let Some(s) = state.atlas_color.lookup(key) {
                return Some((s, true));
            }

            let handle = self.handle_cache.get(&run.font_id)?.clone();
            let raw = crate::font::macos::rasterize_glyph(
                &handle,
                glyph_id,
                run.size_u16 as f32,
                run.is_color,
                run.synthetic_italic,
                run.synthetic_bold,
            )?;
            let is_color = raw.is_color;
            let raster = crate::grid::RasterizedGlyph {
                width: raw.width.min(u16::MAX as u32) as u16,
                height: raw.height.min(u16::MAX as u32) as u16,
                bearing_x: raw.left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                bearing_y: {
                    let top_i16 = raw.top.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                    run.ascent_px.saturating_sub(top_i16)
                },
                bytes: &raw.bytes,
            };
            let slot = if is_color {
                match state.atlas_color.insert(key, raster) {
                    Some(s) => s,
                    None => {
                        if state.atlas_color.grow(&state.device, &state.command_queue) {
                            state.atlas_color.insert(key, raster)?
                        } else {
                            return None;
                        }
                    }
                }
            } else {
                match state.atlas_grayscale.insert(key, raster) {
                    Some(s) => s,
                    None => {
                        if state
                            .atlas_grayscale
                            .grow(&state.device, &state.command_queue)
                        {
                            state.atlas_grayscale.insert(key, raster)?
                        } else {
                            return None;
                        }
                    }
                }
            };
            Some((slot, is_color))
        }

        // non-macOS (swash → VulkanGlyphAtlas or WgpuGlyphAtlas)
        #[cfg(not(target_os = "macos"))]
        {
            // Look up the slot first — backend-agnostic — and
            // rasterize+insert into whichever atlas is initialized.
            // Vulkan takes precedence on Linux when the Vulkan
            // backend is active; wgpu is the fallback.
            #[cfg(target_os = "linux")]
            if self.vulkan.is_some() {
                let state = self.vulkan.as_mut()?;
                if let Some(s) = state.atlas_grayscale.lookup(key) {
                    return Some((s, false));
                }
                if let Some(s) = state.atlas_color.lookup(key) {
                    return Some((s, true));
                }

                let font_entry = self.font_data_cache.get(&run.font_id)?.clone();
                let raw = rasterize_swash_glyph(
                    &mut self.scale_ctx,
                    &font_entry,
                    glyph_id,
                    run.size_u16 as f32,
                    run.synthetic_bold,
                    run.synthetic_italic,
                    self.font_library.inner.read().hinting,
                    run.wght_variation,
                )?;
                let is_color = raw.is_color;
                let raster = crate::grid::RasterizedGlyph {
                    width: raw.width.min(u16::MAX as u32) as u16,
                    height: raw.height.min(u16::MAX as u32) as u16,
                    bearing_x: raw.left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    bearing_y: {
                        let top_i16 =
                            raw.top.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                        run.ascent_px.saturating_sub(top_i16)
                    },
                    bytes: &raw.bytes,
                };
                // The atlas's own `insert` walks existing pages and
                // appends a new one when none fit, so the overlay
                // doesn't need to retry on grow.
                let slot = if is_color {
                    state.atlas_color.insert(key, raster)?
                } else {
                    state.atlas_grayscale.insert(key, raster)?
                };
                return Some((slot, is_color));
            }

            #[cfg(feature = "wgpu")]
            {
                let state = self.wgpu.as_mut()?;

                if let Some(s) = state.atlas_grayscale.lookup(key) {
                    return Some((s, false));
                }
                if let Some(s) = state.atlas_color.lookup(key) {
                    return Some((s, true));
                }

                let font_entry = self.font_data_cache.get(&run.font_id)?.clone();
                let raw = rasterize_swash_glyph(
                    &mut self.scale_ctx,
                    &font_entry,
                    glyph_id,
                    run.size_u16 as f32,
                    run.synthetic_bold,
                    run.synthetic_italic,
                    self.font_library.inner.read().hinting,
                    run.wght_variation,
                )?;
                let is_color = raw.is_color;

                let raster = crate::grid::RasterizedGlyph {
                    width: raw.width.min(u16::MAX as u32) as u16,
                    height: raw.height.min(u16::MAX as u32) as u16,
                    bearing_x: raw.left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    bearing_y: {
                        let top_i16 =
                            raw.top.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                        run.ascent_px.saturating_sub(top_i16)
                    },
                    bytes: &raw.bytes,
                };
                let slot = if is_color {
                    state.atlas_color.insert(key, raster)?
                } else {
                    state.atlas_grayscale.insert(key, raster)?
                };
                Some((slot, is_color))
            }
            #[cfg(not(feature = "wgpu"))]
            {
                let _ = (run, glyph_id);
                None
            }
        }
    }

    /// Software-atlas variant of `rasterize_slot`. Same flow as the
    /// GPU branches: lookup, then OS-native (CoreText) or swash
    /// rasterize, then insert into the matching CPU atlas. Returns
    /// `None` when shaping caches haven't been primed for this
    /// font_id (shouldn't happen — `shape()` always runs first) or
    /// when the atlas is at `ATLAS_MAX_SIZE` and the glyph won't fit.
    #[allow(clippy::type_complexity)]
    fn rasterize_slot_cpu(
        &mut self,
        run: &ShapedRun,
        glyph_id: u16,
        key: crate::grid::GlyphKey,
    ) -> Option<(crate::grid::atlas::AtlasSlot, bool)> {
        // Lookup first — both atlases.
        {
            let state = self.cpu.as_ref()?;
            if let Some(s) = state.atlas_grayscale.lookup(key) {
                return Some((s, false));
            }
            if let Some(s) = state.atlas_color.lookup(key) {
                return Some((s, true));
            }
        }

        // Rasterize. macOS uses CoreText so emoji come out correctly;
        // every other target uses swash.
        #[cfg(target_os = "macos")]
        let (raw_w, raw_h, raw_left, raw_top, raw_is_color, raw_bytes) = {
            let handle = self.handle_cache.get(&run.font_id)?.clone();
            let raw = crate::font::macos::rasterize_glyph(
                &handle,
                glyph_id,
                run.size_u16 as f32,
                run.is_color,
                run.synthetic_italic,
                run.synthetic_bold,
            )?;
            (
                raw.width,
                raw.height,
                raw.left,
                raw.top,
                raw.is_color,
                raw.bytes,
            )
        };
        #[cfg(not(target_os = "macos"))]
        let (raw_w, raw_h, raw_left, raw_top, raw_is_color, raw_bytes) = {
            let font_entry = self.font_data_cache.get(&run.font_id)?.clone();
            let raw = rasterize_swash_glyph(
                &mut self.scale_ctx,
                &font_entry,
                glyph_id,
                run.size_u16 as f32,
                run.synthetic_bold,
                run.synthetic_italic,
                self.font_library.inner.read().hinting,
                run.wght_variation,
            )?;
            (
                raw.width,
                raw.height,
                raw.left,
                raw.top,
                raw.is_color,
                raw.bytes,
            )
        };

        let raster = crate::grid::RasterizedGlyph {
            width: raw_w.min(u16::MAX as u32) as u16,
            height: raw_h.min(u16::MAX as u32) as u16,
            bearing_x: raw_left.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            bearing_y: {
                let top_i16 = raw_top.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                run.ascent_px.saturating_sub(top_i16)
            },
            bytes: &raw_bytes,
        };

        let state = self.cpu.as_mut()?;
        let slot = if raw_is_color {
            state.atlas_color.insert(key, raster).or_else(|| {
                if state.atlas_color.grow() {
                    state.atlas_color.insert(key, raster)
                } else {
                    None
                }
            })?
        } else {
            state.atlas_grayscale.insert(key, raster).or_else(|| {
                if state.atlas_grayscale.grow() {
                    state.atlas_grayscale.insert(key, raster)
                } else {
                    None
                }
            })?
        };
        Some((slot, raw_is_color))
    }

    /// Paint the queued UI text instances into the caller-supplied
    /// `0x00RRGGBB` u32 buffer. Mirrors `text_vertex` /
    /// `grid_text_fragment`: glyph origin = `pos + bearings`; mask
    /// glyphs use `instance.color`, color glyphs sample directly.
    /// No-op when CPU state is absent or no instances were queued.
    pub fn render_cpu_base(&self, buf: &mut [u32], buf_w: u32, buf_h: u32) {
        let boundary = self.base_instance_count();
        self.render_cpu_instances(buf, buf_w, buf_h, &self.instances[..boundary]);
    }

    pub fn render_cpu_modal(&self, buf: &mut [u32], buf_w: u32, buf_h: u32) {
        let boundary = self.base_instance_count();
        self.render_cpu_instances(buf, buf_w, buf_h, &self.instances[boundary..]);
    }

    fn render_cpu_instances(
        &self,
        buf: &mut [u32],
        buf_w: u32,
        buf_h: u32,
        instances: &[TextInstance],
    ) {
        if instances.is_empty() {
            return;
        }
        let Some(state) = self.cpu.as_ref() else {
            return;
        };
        let buf_w_i = buf_w as i32;
        let buf_h_i = buf_h as i32;
        let mask = state.atlas_grayscale.pixels();
        let mask_side = state.atlas_grayscale.side() as usize;
        let color_atlas = state.atlas_color.pixels();
        let color_side = state.atlas_color.side() as usize;

        for inst in instances {
            let gw = inst.glyph_size[0] as i32;
            let gh = inst.glyph_size[1] as i32;
            if gw <= 0 || gh <= 0 {
                continue;
            }
            let glyph_x = (inst.pos[0] + inst.bearings[0] as f32) as i32;
            let glyph_y = (inst.pos[1] + inst.bearings[1] as f32) as i32;
            let ax = inst.glyph_pos[0] as usize;
            let ay = inst.glyph_pos[1] as usize;

            if inst.atlas == 1 {
                blit_text_color(
                    buf,
                    buf_w_i,
                    buf_h_i,
                    glyph_x,
                    glyph_y,
                    gw,
                    gh,
                    color_atlas,
                    color_side,
                    ax,
                    ay,
                );
            } else {
                blit_text_mask(
                    buf, buf_w_i, buf_h_i, glyph_x, glyph_y, gw, gh, mask, mask_side, ax,
                    ay, inst.color,
                );
            }
        }
    }

    //  macOS GPU backend

    #[cfg(target_os = "macos")]
    pub fn init_metal(
        &mut self,
        device: &metal::Device,
        command_queue: &metal::CommandQueue,
    ) {
        if self.metal.is_some() {
            return;
        }
        let pipeline = build_text_pipeline_metal(device);
        let instance_capacity: usize = 256;
        let frames = crate::grid::metal::FRAMES_IN_FLIGHT_PUB;
        let instance_buffers = (0..frames)
            .map(|_| alloc_instance_buffer_metal(device, instance_capacity))
            .collect();
        self.metal = Some(TextMetalState {
            device: device.to_owned(),
            command_queue: command_queue.to_owned(),
            atlas_grayscale: crate::grid::metal::MetalGlyphAtlas::new_grayscale(device),
            atlas_color: crate::grid::metal::MetalGlyphAtlas::new_color(device),
            pipeline,
            instance_buffers,
            instance_capacities: vec![instance_capacity; frames],
        });
    }

    #[cfg(target_os = "macos")]
    pub fn render_metal_base(
        &mut self,
        encoder: &metal::RenderCommandEncoderRef,
        viewport: [f32; 2],
        frame: usize,
    ) {
        let instance_count = self.instances.len();
        let base_count = self.base_instance_count();
        if instance_count == 0 {
            return;
        }
        let Some(state) = self.metal.as_mut() else {
            return;
        };

        let slot = frame % state.instance_buffers.len();
        if instance_count > state.instance_capacities[slot] {
            let new_cap = instance_count.next_power_of_two().max(256);
            state.instance_buffers[slot] =
                alloc_instance_buffer_metal(&state.device, new_cap);
            state.instance_capacities[slot] = new_cap;
        }

        unsafe {
            let dst = state.instance_buffers[slot].contents() as *mut TextInstance;
            std::ptr::copy_nonoverlapping(self.instances.as_ptr(), dst, instance_count);
        }

        encoder.set_render_pipeline_state(&state.pipeline);
        encoder.set_vertex_buffer(0, Some(&state.instance_buffers[slot]), 0);
        let vp: [f32; 2] = viewport;
        encoder.set_vertex_bytes(
            1,
            std::mem::size_of::<[f32; 2]>() as u64,
            vp.as_ptr() as *const std::ffi::c_void,
        );
        encoder.set_fragment_texture(0, Some(&state.atlas_grayscale.texture));
        encoder.set_fragment_texture(1, Some(&state.atlas_color.texture));

        encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::TriangleStrip,
            0,
            4,
            base_count as u64,
        );
    }

    #[cfg(target_os = "macos")]
    pub fn render_metal_modal(
        &mut self,
        encoder: &metal::RenderCommandEncoderRef,
        viewport: [f32; 2],
        frame: usize,
    ) {
        let start = self.base_instance_count();
        let count = self.instances.len().saturating_sub(start);
        if count == 0 {
            return;
        }
        let Some(state) = self.metal.as_mut() else {
            return;
        };
        let slot = frame % state.instance_buffers.len();
        encoder.set_render_pipeline_state(&state.pipeline);
        encoder.set_vertex_buffer(
            0,
            Some(&state.instance_buffers[slot]),
            (start * std::mem::size_of::<TextInstance>()) as u64,
        );
        let vp: [f32; 2] = viewport;
        encoder.set_vertex_bytes(
            1,
            std::mem::size_of::<[f32; 2]>() as u64,
            vp.as_ptr() as *const std::ffi::c_void,
        );
        encoder.set_fragment_texture(0, Some(&state.atlas_grayscale.texture));
        encoder.set_fragment_texture(1, Some(&state.atlas_color.texture));
        encoder.draw_primitives_instanced(
            metal::MTLPrimitiveType::TriangleStrip,
            0,
            4,
            count as u64,
        );
    }

    //  wgpu GPU backend

    #[cfg(all(feature = "wgpu", not(target_os = "macos")))]
    pub fn init_wgpu(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
    ) {
        if self.wgpu.is_some() {
            return;
        }
        let atlas_grayscale =
            crate::grid::webgpu::WgpuGlyphAtlas::new_grayscale(device, queue.clone());
        let atlas_color =
            crate::grid::webgpu::WgpuGlyphAtlas::new_color(device, queue.clone());

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sugarloaf.text.uniforms"),
            size: 16, // vec2<f32> viewport + vec2<f32> pad (WGSL min alignment)
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bgl =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("sugarloaf.text.uniform_bgl"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(16),
                    },
                    count: None,
                }],
            });
        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sugarloaf.text.uniform_bg"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let atlas_bgl = create_text_atlas_bgl_wgpu(device);
        let atlas_bind_group = create_text_atlas_bg_wgpu(
            device,
            &atlas_bgl,
            atlas_grayscale.view(),
            atlas_color.view(),
        );

        let pipeline = build_text_pipeline_wgpu(
            device,
            format,
            &[Some(&uniform_bgl), Some(&atlas_bgl)],
        );
        let instance_capacity: usize = 256;
        let instance_buffer = alloc_instance_buffer_wgpu(device, instance_capacity);

        self.wgpu = Some(TextWgpuState {
            device: device.to_owned(),
            queue: queue.to_owned(),
            atlas_grayscale,
            atlas_color,
            uniform_buffer,
            uniform_bind_group,
            atlas_bind_group,
            atlas_bind_group_layout: atlas_bgl,
            pipeline,
            instance_buffer,
            instance_capacity,
        });
    }

    /// Record the UI text pass into `render_pass`. No-op if wgpu state
    /// isn't initialised or there are no instances this frame.
    #[cfg(all(feature = "wgpu", not(target_os = "macos")))]
    pub fn render_wgpu_base<'pass>(
        &'pass mut self,
        render_pass: &mut wgpu::RenderPass<'pass>,
        viewport: [f32; 2],
    ) {
        let instance_count = self.instances.len();
        let base_count = self.base_instance_count();
        if instance_count == 0 {
            return;
        }
        let Some(state) = self.wgpu.as_mut() else {
            return;
        };

        // Upload uniforms (viewport + 8 bytes pad).
        let uniforms: [f32; 4] = [viewport[0], viewport[1], 0.0, 0.0];
        state.queue.write_buffer(
            &state.uniform_buffer,
            0,
            bytemuck::cast_slice(&uniforms),
        );

        // Grow instance buffer if necessary.
        if instance_count > state.instance_capacity {
            let new_cap = instance_count.next_power_of_two().max(256);
            state.instance_buffer = alloc_instance_buffer_wgpu(&state.device, new_cap);
            state.instance_capacity = new_cap;
        }

        // Upload instances.
        state.queue.write_buffer(
            &state.instance_buffer,
            0,
            bytemuck_instances(&self.instances),
        );

        render_pass.set_pipeline(&state.pipeline);
        render_pass.set_bind_group(0, &state.uniform_bind_group, &[]);
        render_pass.set_bind_group(1, &state.atlas_bind_group, &[]);
        render_pass.set_vertex_buffer(0, state.instance_buffer.slice(..));
        render_pass.draw(0..4, 0..base_count as u32);
    }

    #[cfg(all(feature = "wgpu", not(target_os = "macos")))]
    pub fn render_wgpu_modal<'pass>(
        &'pass mut self,
        render_pass: &mut wgpu::RenderPass<'pass>,
    ) {
        let start = self.base_instance_count();
        let end = self.instances.len();
        if start == end {
            return;
        }
        let Some(state) = self.wgpu.as_mut() else {
            return;
        };
        render_pass.set_pipeline(&state.pipeline);
        render_pass.set_bind_group(0, &state.uniform_bind_group, &[]);
        render_pass.set_bind_group(1, &state.atlas_bind_group, &[]);
        render_pass.set_vertex_buffer(0, state.instance_buffer.slice(..));
        render_pass.draw(0..4, start as u32..end as u32);
    }
    //  Vulkan GPU backend

    #[cfg(target_os = "linux")]
    pub fn init_vulkan(&mut self, ctx: &crate::context::vulkan::VulkanContext) {
        if self.vulkan.is_some() {
            return;
        }
        let state = build_text_vulkan_state(ctx);
        self.vulkan = Some(state);
    }

    /// Pre-pass hook: drain pending atlas uploads into `cmd`. MUST be
    /// called BEFORE `Sugarloaf::render_vulkan` opens its
    /// dynamic-rendering pass (matches `GridRenderer::prepare_vulkan`).
    /// No-op when neither atlas has pending uploads.
    #[cfg(target_os = "linux")]
    pub fn prepare_vulkan(
        &mut self,
        _ctx: &crate::context::vulkan::VulkanContext,
        cmd: ash::vk::CommandBuffer,
        slot: usize,
    ) {
        let Some(state) = self.vulkan.as_mut() else {
            return;
        };
        state
            .atlas_grayscale
            .flush_uploads(&state.shared, cmd, slot);
        state.atlas_color.flush_uploads(&state.shared, cmd, slot);
    }

    /// Record the UI text pass into `cmd`. Caller has already opened
    /// the dynamic-rendering pass and set viewport/scissor. No-op
    /// when no instances were recorded this frame or the Vulkan
    /// state isn't initialised.
    #[cfg(target_os = "linux")]
    pub fn render_vulkan_base(
        &mut self,
        cmd: ash::vk::CommandBuffer,
        slot: usize,
        viewport: [f32; 2],
    ) {
        self.render_vulkan_phase(cmd, slot, viewport, false);
    }

    #[cfg(target_os = "linux")]
    pub fn render_vulkan_modal(
        &mut self,
        cmd: ash::vk::CommandBuffer,
        slot: usize,
        viewport: [f32; 2],
    ) {
        self.render_vulkan_phase(cmd, slot, viewport, true);
    }

    /// Render one label phase into its independent per-frame buffer.
    /// This prevents host writes for a modal from mutating an earlier
    /// queued base draw before the Vulkan submission executes.
    #[cfg(target_os = "linux")]
    fn render_vulkan_phase(
        &mut self,
        cmd: ash::vk::CommandBuffer,
        slot: usize,
        viewport: [f32; 2],
        modal: bool,
    ) {
        let boundary = self.base_instance_count();
        let instances = if modal {
            &self.instances[boundary..]
        } else {
            &self.instances[..boundary]
        };
        if instances.is_empty() {
            return;
        }
        let Some(state) = self.vulkan.as_mut() else {
            return;
        };

        // Upload uniforms (viewport + 8B pad — std140).
        let uniforms: [f32; 4] = [viewport[0], viewport[1], 0.0, 0.0];
        unsafe {
            let dst = state.uniform_buffers[slot].as_mut_ptr() as *mut [f32; 4];
            std::ptr::write(dst, uniforms);
        }

        // Bucket instances by (atlas_kind, page) into contiguous
        // ranges of the per-slot vertex buffer. Each `cmd_draw` binds
        // one page's descriptor set + one kind via push constant, so
        // mismatched instances can't share a draw. Typical overlay:
        // 1–2 buckets (a few glyphs on page 0, both kinds at most),
        // so the linear-search grouping is cheap.
        let mut groups: Vec<((u8, u8), Vec<TextInstance>)> = Vec::with_capacity(4);
        for inst in instances {
            let key = (inst.atlas, inst.page);
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some(g) => g.1.push(*inst),
                None => groups.push((key, vec![*inst])),
            }
        }
        let mut bucketed: Vec<TextInstance> = Vec::with_capacity(instances.len());
        let mut buckets: Vec<((u8, u8), u32, u32)> = Vec::with_capacity(groups.len());
        for ((kind, page), insts) in groups.into_iter() {
            let start = bucketed.len() as u32;
            let count = insts.len() as u32;
            bucketed.extend_from_slice(&insts);
            buckets.push(((kind, page), start, count));
        }

        // Grow per-slot instance buffer if needed.
        let instance_count = bucketed.len();
        let needed_bytes = instance_count * std::mem::size_of::<TextInstance>();
        let shared = state.shared.clone();
        let (instance_buffers, instance_capacity) = if modal {
            (
                &mut state.modal_instance_buffers,
                &mut state.modal_instance_capacity,
            )
        } else {
            (&mut state.instance_buffers, &mut state.instance_capacity)
        };
        if instance_count > instance_capacity[slot] {
            let new_cap = instance_count.next_power_of_two().max(256);
            instance_buffers[slot] =
                Some(crate::context::vulkan::allocate_host_visible_buffer_raw(
                    &shared,
                    (new_cap * std::mem::size_of::<TextInstance>()) as u64,
                    ash::vk::BufferUsageFlags::VERTEX_BUFFER,
                ));
            instance_capacity[slot] = new_cap;
        }
        let instance_buf = instance_buffers[slot].as_ref().unwrap();
        unsafe {
            std::ptr::copy_nonoverlapping(
                bucketed.as_ptr() as *const u8,
                instance_buf.as_mut_ptr(),
                needed_bytes,
            );
        }

        unsafe {
            state.shared.cmd_bind_pipeline(
                cmd,
                ash::vk::PipelineBindPoint::GRAPHICS,
                state.pipeline,
            );
            // Uniform set at slot 0 is the same across all buckets.
            state.shared.cmd_bind_descriptor_sets(
                cmd,
                ash::vk::PipelineBindPoint::GRAPHICS,
                state.pipeline_layout,
                0,
                &[state.uniform_descriptor_sets[slot]],
                &[],
            );
            state
                .shared
                .cmd_bind_vertex_buffers(cmd, 0, &[instance_buf.handle()], &[0]);

            // One draw per (kind, page) bucket.
            for &((kind, page), start, count) in &buckets {
                let set = if kind == 1 {
                    state.atlas_color.page_descriptor_set(page)
                } else {
                    state.atlas_grayscale.page_descriptor_set(page)
                };
                state.shared.cmd_bind_descriptor_sets(
                    cmd,
                    ash::vk::PipelineBindPoint::GRAPHICS,
                    state.pipeline_layout,
                    1,
                    &[set],
                    &[],
                );
                let is_color: u32 = if kind == 1 { 1 } else { 0 };
                state.shared.cmd_push_constants(
                    cmd,
                    state.pipeline_layout,
                    ash::vk::ShaderStageFlags::FRAGMENT,
                    0,
                    &is_color.to_ne_bytes(),
                );
                state.shared.cmd_draw(cmd, 4, count, 0, start);
            }
        }
    }
}

//  Helpers

#[inline]
fn shaped_width(run: &ShapedRun) -> f32 {
    run.glyphs.iter().map(|g| g.advance).sum()
}

#[cfg(all(feature = "wgpu", not(target_os = "macos")))]
fn bytemuck_instances(insts: &[TextInstance]) -> &[u8] {
    // Safety: TextInstance is repr(C) with all-primitive fields (no
    // padding surprises thanks to 4-byte alignment + explicit _pad).
    // This is the same pattern sugarloaf uses for other instance
    // buffers (e.g. grid's CellBg upload).
    unsafe {
        std::slice::from_raw_parts(
            insts.as_ptr() as *const u8,
            std::mem::size_of_val(insts),
        )
    }
}

//  Swash rasterize — non-macOS

#[cfg(not(target_os = "macos"))]
pub struct SwashRawGlyph {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub is_color: bool,
    pub bytes: Vec<u8>,
}

/// Rasterize one glyph with swash. Terminal cells and interface text both draw
/// through here, so a reused [`swash::scale::ScaleContext`] is handled in one
/// place.
#[cfg(not(target_os = "macos"))]
#[allow(clippy::too_many_arguments)]
pub fn rasterize_swash_glyph(
    scale_ctx: &mut swash::scale::ScaleContext,
    font_entry: &(crate::font::SharedData, u32, swash::CacheKey),
    glyph_id: u16,
    size_px: f32,
    synthetic_bold: bool,
    synthetic_italic: bool,
    hint: bool,
    wght_variation: Option<f32>,
) -> Option<SwashRawGlyph> {
    use swash::scale::{
        image::{Content, Image as GlyphImage},
        Render, Source,
    };
    use swash::zeno::{Angle, Format, Transform};
    use swash::{FontRef, Setting};

    let font_ref = FontRef {
        data: font_entry.0.as_ref(),
        offset: font_entry.1,
        key: font_entry.2,
    };

    // wght axis tag — variable-font fallback faces use this to pick the
    // right outlines (regular vs. bold) from a single source file.
    const WGHT_TAG: swash::Tag = u32::from_be_bytes(*b"wght");
    let wght_var = wght_variation.map(|v| Setting {
        tag: WGHT_TAG,
        value: v,
    });
    let var_slice: &[Setting<f32>] = match wght_var {
        Some(ref s) => std::slice::from_ref(s),
        None => &[],
    };

    // `ScaleContext` keeps the variation coordinates of its previous scaler and
    // `variations` only overwrites the axes it is given. Without this reset a
    // regular glyph first rasterized after a bold one would inherit `wght`.
    let mut scaler = scale_ctx
        .builder(font_ref)
        .hint(hint)
        .size(size_px)
        .normalized_coords(std::iter::empty::<swash::NormalizedCoord>())
        .variations(var_slice.iter().copied())
        .build();

    let sources: &[Source] =
        match crate::font::select_color_bitmap(font_ref, glyph_id, size_px) {
            Some(bitmap) => &[Source::ColorOutline(0), bitmap, Source::Outline],
            None => &[Source::ColorOutline(0), Source::Outline],
        };
    let mut image = GlyphImage::new();
    let embolden_amount = if synthetic_bold {
        (size_px / 14.0).max(1.0)
    } else {
        0.0
    };
    let rendered = Render::new(sources)
        .format(Format::Alpha)
        .embolden(embolden_amount)
        .transform(if synthetic_italic {
            Some(Transform::skew(
                Angle::from_degrees(14.0),
                Angle::from_degrees(0.0),
            ))
        } else {
            None
        })
        .render_into(&mut scaler, glyph_id, &mut image);

    if !rendered {
        return None;
    }

    crate::font::normalize_color_bitmap(&mut image);
    let is_color = image.content == Content::Color;
    Some(SwashRawGlyph {
        width: image.placement.width,
        height: image.placement.height,
        left: image.placement.left,
        top: image.placement.top,
        is_color,
        bytes: image.data,
    })
}

//  Metal pipeline construction

#[cfg(target_os = "macos")]
fn build_text_pipeline_metal(device: &metal::Device) -> metal::RenderPipelineState {
    use metal::{
        MTLBlendFactor, MTLBlendOperation, MTLPixelFormat, MTLVertexFormat,
        MTLVertexStepFunction, RenderPipelineDescriptor, VertexDescriptor,
    };

    let shader_source = include_str!("grid/shaders/grid.metal");
    let library = device
        .new_library_with_source(shader_source, &metal::CompileOptions::new())
        .expect("grid.metal failed to compile (text)");

    let vertex_fn = library
        .get_function("text_vertex", None)
        .expect("text_vertex not found");
    let fragment_fn = library
        .get_function("grid_text_fragment", None)
        .expect("grid_text_fragment not found");

    let vd = VertexDescriptor::new();
    let attrs = vd.attributes();
    // attribute 0: pos [f32;2] @ 0
    let a = attrs.object_at(0).unwrap();
    a.set_format(MTLVertexFormat::Float2);
    a.set_buffer_index(0);
    a.set_offset(0);
    // attribute 1: glyph_pos [u32;2] @ 8
    let a = attrs.object_at(1).unwrap();
    a.set_format(MTLVertexFormat::UInt2);
    a.set_buffer_index(0);
    a.set_offset(8);
    // attribute 2: glyph_size [u32;2] @ 16
    let a = attrs.object_at(2).unwrap();
    a.set_format(MTLVertexFormat::UInt2);
    a.set_buffer_index(0);
    a.set_offset(16);
    // attribute 3: bearings [i16;2] @ 24
    let a = attrs.object_at(3).unwrap();
    a.set_format(MTLVertexFormat::Short2);
    a.set_buffer_index(0);
    a.set_offset(24);
    // attribute 4: color [u8;4] @ 28
    let a = attrs.object_at(4).unwrap();
    a.set_format(MTLVertexFormat::UChar4);
    a.set_buffer_index(0);
    a.set_offset(28);
    // attribute 5: atlas u8 @ 32
    let a = attrs.object_at(5).unwrap();
    a.set_format(MTLVertexFormat::UChar);
    a.set_buffer_index(0);
    a.set_offset(32);

    let layout = vd.layouts().object_at(0).unwrap();
    layout.set_stride(std::mem::size_of::<TextInstance>() as u64);
    layout.set_step_function(MTLVertexStepFunction::PerInstance);
    layout.set_step_rate(1);

    let descriptor = RenderPipelineDescriptor::new();
    descriptor.set_label("sugarloaf.text");
    descriptor.set_vertex_function(Some(&vertex_fn));
    descriptor.set_fragment_function(Some(&fragment_fn));
    descriptor.set_vertex_descriptor(Some(vd));

    let color = descriptor
        .color_attachments()
        .object_at(0)
        .expect("color attachment 0 missing");
    color.set_pixel_format(MTLPixelFormat::BGRA8Unorm);
    color.set_blending_enabled(true);
    color.set_source_rgb_blend_factor(MTLBlendFactor::One);
    color.set_destination_rgb_blend_factor(MTLBlendFactor::OneMinusSourceAlpha);
    color.set_rgb_blend_operation(MTLBlendOperation::Add);
    color.set_source_alpha_blend_factor(MTLBlendFactor::One);
    color.set_destination_alpha_blend_factor(MTLBlendFactor::OneMinusSourceAlpha);
    color.set_alpha_blend_operation(MTLBlendOperation::Add);

    device
        .new_render_pipeline_state(&descriptor)
        .expect("sugarloaf.text pipeline state creation failed")
}

#[cfg(target_os = "macos")]
fn alloc_instance_buffer_metal(device: &metal::Device, capacity: usize) -> metal::Buffer {
    let size = (capacity.max(1) * std::mem::size_of::<TextInstance>()) as u64;
    device.new_buffer(size, metal::MTLResourceOptions::StorageModeShared)
}

//  wgpu pipeline construction

#[cfg(all(feature = "wgpu", not(target_os = "macos")))]
fn create_text_atlas_bgl_wgpu(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("sugarloaf.text.atlas_bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    })
}

#[cfg(all(feature = "wgpu", not(target_os = "macos")))]
fn create_text_atlas_bg_wgpu(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    grayscale: &wgpu::TextureView,
    color: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("sugarloaf.text.atlas_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(grayscale),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(color),
            },
        ],
    })
}

#[cfg(all(feature = "wgpu", not(target_os = "macos")))]
fn alloc_instance_buffer_wgpu(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    let size = (capacity.max(1) * std::mem::size_of::<TextInstance>()) as u64;
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("sugarloaf.text.instances"),
        size,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(all(feature = "wgpu", not(target_os = "macos")))]
fn build_text_pipeline_wgpu(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    bind_group_layouts: &[Option<&wgpu::BindGroupLayout>],
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sugarloaf.text.wgsl"),
        source: wgpu::ShaderSource::Wgsl(include_str!("text_shader.wgsl").into()),
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("sugarloaf.text.pipeline_layout"),
        bind_group_layouts,
        immediate_size: 0,
    });

    let stride = std::mem::size_of::<TextInstance>() as u64;
    let attrs = [
        // location 0: pos [f32;2] @ 0
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 0,
            shader_location: 0,
        },
        // location 1: glyph_pos [u32;2] @ 8
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32x2,
            offset: 8,
            shader_location: 1,
        },
        // location 2: glyph_size [u32;2] @ 16
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32x2,
            offset: 16,
            shader_location: 2,
        },
        // location 3: bearings [i16;2] @ 24 → Sint16x2 (sign-ext)
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Sint16x2,
            offset: 24,
            shader_location: 3,
        },
        // location 4: color [u8;4] @ 28 → Unorm8x4
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Unorm8x4,
            offset: 28,
            shader_location: 4,
        },
        // location 5: atlas u8 + _pad[3] @ 32 → Uint8x4 (we use .x only)
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint8x4,
            offset: 32,
            shader_location: 5,
        },
    ];
    let vbuf = wgpu::VertexBufferLayout {
        array_stride: stride,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &attrs,
    };

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("sugarloaf.text.pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("text_vertex"),
            buffers: &[Some(vbuf)],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("text_fragment"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(premul_blend_wgpu()),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(all(feature = "wgpu", not(target_os = "macos")))]
fn premul_blend_wgpu() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

//  Vulkan pipeline + state construction

// Compiled at build time by `sugarloaf/build.rs`. The fragment
// shader is shared with the grid text pass — same atlas sampling,
// same inputs.
#[cfg(target_os = "linux")]
const UI_TEXT_VERT_SPV: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/ui_text.vert.spv"));
#[cfg(target_os = "linux")]
const UI_TEXT_FRAG_SPV: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/grid_text.frag.spv"));

#[cfg(target_os = "linux")]
fn build_text_vulkan_state(
    ctx: &crate::context::vulkan::VulkanContext,
) -> TextVulkanState {
    use crate::context::vulkan::FRAMES_IN_FLIGHT;
    use ash::vk;

    let shared = ctx.shared().clone();
    let device = &shared.raw;

    let sampler = create_text_sampler(device);

    let uniform_buffers = std::array::from_fn(|_| {
        ctx.allocate_host_visible_buffer(16, vk::BufferUsageFlags::UNIFORM_BUFFER)
    });

    // Layouts: set 0 = uniform (per slot), set 1 = one atlas page
    // (combined image+sampler at binding 0). Each `(kind, page)`
    // bucket of instances binds a different set 1 at draw time.
    let uniform_descriptor_set_layout = unsafe {
        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::VERTEX)];
        let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        device
            .create_descriptor_set_layout(&info, None)
            .expect("create_descriptor_set_layout(ui_text uniform)")
    };
    let atlas_descriptor_set_layout = unsafe {
        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        device
            .create_descriptor_set_layout(&info, None)
            .expect("create_descriptor_set_layout(ui_text atlas)")
    };

    // Pool sized for the uniform sets + one descriptor set per atlas
    // page either kind can ever allocate (`MAX_PAGES × 2`). Pages are
    // never freed for the renderer's lifetime, so the pool is sized
    // once and never grown.
    const MAX_PAGES_PER_KIND: u32 = 16;
    let max_atlas_sets = MAX_PAGES_PER_KIND * 2;
    let descriptor_pool = unsafe {
        let sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::UNIFORM_BUFFER,
                descriptor_count: FRAMES_IN_FLIGHT as u32,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                descriptor_count: max_atlas_sets,
            },
        ];
        let info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(FRAMES_IN_FLIGHT as u32 + max_atlas_sets)
            .pool_sizes(&sizes);
        device
            .create_descriptor_pool(&info, None)
            .expect("create_descriptor_pool(ui_text)")
    };

    let uniform_descriptor_sets = unsafe {
        let layouts = [uniform_descriptor_set_layout; FRAMES_IN_FLIGHT];
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(descriptor_pool)
            .set_layouts(&layouts);
        let sets = device
            .allocate_descriptor_sets(&info)
            .expect("allocate_descriptor_sets(ui_text uniform)");
        let mut out = [vk::DescriptorSet::null(); FRAMES_IN_FLIGHT];
        out.copy_from_slice(&sets);
        out
    };

    // Update uniform descriptor sets.
    for slot in 0..FRAMES_IN_FLIGHT {
        let uniform_info = vk::DescriptorBufferInfo::default()
            .buffer(uniform_buffers[slot].handle())
            .offset(0)
            .range(uniform_buffers[slot].size());
        let infos = [uniform_info];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(uniform_descriptor_sets[slot])
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
            .buffer_info(&infos);
        unsafe {
            device.update_descriptor_sets(&[write], &[]);
        }
    }

    // Atlases — each allocates its initial page's descriptor set from
    // the pool we just built, and any further pages will allocate
    // from the same pool on demand. Set layout + sampler are shared
    // by both atlases.
    let atlas_grayscale = crate::grid::vulkan::VulkanGlyphAtlas::new_grayscale(
        ctx,
        descriptor_pool,
        atlas_descriptor_set_layout,
        sampler,
    );
    let atlas_color = crate::grid::vulkan::VulkanGlyphAtlas::new_color(
        ctx,
        descriptor_pool,
        atlas_descriptor_set_layout,
        sampler,
    );

    // Push constant `is_color: u32` switches sampling mode per draw —
    // see `grid_text.frag.glsl` (shared with the grid text pass).
    let pipeline_layout = unsafe {
        let set_layouts = [uniform_descriptor_set_layout, atlas_descriptor_set_layout];
        let push_constants = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(4)];
        let info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&set_layouts)
            .push_constant_ranges(&push_constants);
        device
            .create_pipeline_layout(&info, None)
            .expect("create_pipeline_layout(ui_text)")
    };
    let pipeline = build_ui_text_pipeline_vulkan(
        device,
        ctx.pipeline_cache(),
        pipeline_layout,
        ctx.swapchain_format(),
    );

    TextVulkanState {
        shared,
        atlas_grayscale,
        atlas_color,
        sampler,
        uniform_buffers,
        instance_buffers: std::array::from_fn(|_| None),
        instance_capacity: [0; FRAMES_IN_FLIGHT],
        descriptor_pool,
        modal_instance_buffers: std::array::from_fn(|_| None),
        modal_instance_capacity: [0; FRAMES_IN_FLIGHT],
        uniform_descriptor_set_layout,
        atlas_descriptor_set_layout,
        uniform_descriptor_sets,
        pipeline_layout,
        pipeline,
    }
}

#[cfg(target_os = "linux")]
fn create_text_sampler(device: &ash::Device) -> ash::vk::Sampler {
    use ash::vk;
    let info = vk::SamplerCreateInfo::default()
        .mag_filter(vk::Filter::NEAREST)
        .min_filter(vk::Filter::NEAREST)
        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
    unsafe {
        device
            .create_sampler(&info, None)
            .expect("create_sampler(ui_text)")
    }
}

#[cfg(target_os = "linux")]
fn build_ui_text_pipeline_vulkan(
    device: &ash::Device,
    pipeline_cache: ash::vk::PipelineCache,
    layout: ash::vk::PipelineLayout,
    color_format: ash::vk::Format,
) -> ash::vk::Pipeline {
    use ash::vk;

    let vert = load_shader_module_vulkan(device, UI_TEXT_VERT_SPV);
    let frag = load_shader_module_vulkan(device, UI_TEXT_FRAG_SPV);
    let entry = c"main";
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vert)
            .name(entry),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(frag)
            .name(entry),
    ];

    // Vertex input mirrors `TextInstance` (36 bytes).
    let bindings = [vk::VertexInputBindingDescription::default()
        .binding(0)
        .stride(std::mem::size_of::<TextInstance>() as u32)
        .input_rate(vk::VertexInputRate::INSTANCE)];
    let attrs = [
        // 0: pos vec2 @ 0
        vk::VertexInputAttributeDescription::default()
            .location(0)
            .binding(0)
            .format(vk::Format::R32G32_SFLOAT)
            .offset(0),
        // 1: glyph_pos uvec2 @ 8
        vk::VertexInputAttributeDescription::default()
            .location(1)
            .binding(0)
            .format(vk::Format::R32G32_UINT)
            .offset(8),
        // 2: glyph_size uvec2 @ 16
        vk::VertexInputAttributeDescription::default()
            .location(2)
            .binding(0)
            .format(vk::Format::R32G32_UINT)
            .offset(16),
        // 3: bearings ivec2 @ 24
        vk::VertexInputAttributeDescription::default()
            .location(3)
            .binding(0)
            .format(vk::Format::R16G16_SINT)
            .offset(24),
        // 4: color vec4 @ 28
        vk::VertexInputAttributeDescription::default()
            .location(4)
            .binding(0)
            .format(vk::Format::R8G8B8A8_UNORM)
            .offset(28),
        // `atlas` (offset 32) and `page` (offset 33) live in the
        // host-side struct so `render_vulkan` can bucket instances,
        // but the shader doesn't read either — the bound descriptor
        // set already implies which page is sampled, and a push
        // constant carries the kind.
    ];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attrs);

    let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_STRIP);
    let viewport_state = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
        .line_width(1.0);
    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);

    // Premultiplied-over-from-one — fragment returns premultiplied.
    let blend_attachment = vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .alpha_blend_op(vk::BlendOp::ADD)
        .color_write_mask(vk::ColorComponentFlags::RGBA);
    let blend_attachments = [blend_attachment];
    let color_blend =
        vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);

    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic_state =
        vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

    let color_attachment_formats = [color_format];
    let mut rendering = vk::PipelineRenderingCreateInfo::default()
        .color_attachment_formats(&color_attachment_formats);

    let pipeline_info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&input_assembly)
        .viewport_state(&viewport_state)
        .rasterization_state(&rasterization)
        .multisample_state(&multisample)
        .color_blend_state(&color_blend)
        .dynamic_state(&dynamic_state)
        .layout(layout)
        .push_next(&mut rendering);

    let pipeline = unsafe {
        device
            .create_graphics_pipelines(pipeline_cache, &[pipeline_info], None)
            .map_err(|(_, e)| e)
            .expect("create_graphics_pipelines(ui_text)")[0]
    };
    unsafe {
        device.destroy_shader_module(vert, None);
        device.destroy_shader_module(frag, None);
    }
    pipeline
}

#[cfg(target_os = "linux")]
fn load_shader_module_vulkan(
    device: &ash::Device,
    bytes: &[u8],
) -> ash::vk::ShaderModule {
    use ash::vk;
    let code = ash::util::read_spv(&mut std::io::Cursor::new(bytes))
        .expect("read_spv (embedded ui_text shader is valid)");
    let info = vk::ShaderModuleCreateInfo::default().code(&code);
    unsafe {
        device
            .create_shader_module(&info, None)
            .expect("create_shader_module(ui_text)")
    }
}

#[cfg(target_os = "linux")]
impl Drop for TextVulkanState {
    fn drop(&mut self) {
        unsafe {
            // Idle before tearing down. The shared `Arc<VkShared>`
            // keeps the underlying device alive across this Drop —
            // `vkDestroyDevice` runs only when the last clone goes,
            // so ordering relative to other holders (`VulkanContext`,
            // grid renderers, etc.) is no longer load-bearing.
            let _ = self.shared.device_wait_idle();
            self.shared.destroy_pipeline(self.pipeline, None);
            self.shared
                .destroy_pipeline_layout(self.pipeline_layout, None);
            self.shared
                .destroy_descriptor_pool(self.descriptor_pool, None);
            self.shared
                .destroy_descriptor_set_layout(self.atlas_descriptor_set_layout, None);
            self.shared
                .destroy_descriptor_set_layout(self.uniform_descriptor_set_layout, None);
            self.shared.destroy_sampler(self.sampler, None);
            // Buffers + atlas images drop themselves.
        }
    }
}

//  CPU blit helpers for `Text::render_cpu`. Same blend model as
//  `grid::cpu`: premultiplied source-over against an opaque
//  `0x00RRGGBB` destination.

#[inline]
fn pack_opaque(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

#[inline]
fn blend_premul_over(src: [u8; 4], dst: u32) -> u32 {
    let sa = src[3] as u32;
    if sa == 0 {
        return dst;
    }
    if sa == 255 {
        return pack_opaque(src[0], src[1], src[2]);
    }
    let inv = 255 - sa;
    let dr = (dst >> 16) & 0xff;
    let dg = (dst >> 8) & 0xff;
    let db = dst & 0xff;
    let or = src[0] as u32 + (dr * inv + 127) / 255;
    let og = src[1] as u32 + (dg * inv + 127) / 255;
    let ob = src[2] as u32 + (db * inv + 127) / 255;
    pack_opaque(or.min(255) as u8, og.min(255) as u8, ob.min(255) as u8)
}

#[allow(clippy::too_many_arguments)]
fn blit_text_mask(
    buf: &mut [u32],
    buf_w: i32,
    buf_h: i32,
    glyph_x: i32,
    glyph_y: i32,
    gw: i32,
    gh: i32,
    atlas: &[u8],
    atlas_side: usize,
    ax: usize,
    ay: usize,
    color: [u8; 4],
) {
    if color[3] == 0 {
        return;
    }
    let stride = buf_w as usize;
    let x_start = glyph_x.max(0);
    let y_start = glyph_y.max(0);
    let x_end = (glyph_x + gw).min(buf_w);
    let y_end = (glyph_y + gh).min(buf_h);
    if x_end <= x_start || y_end <= y_start {
        return;
    }
    let r = color[0] as u32;
    let g = color[1] as u32;
    let b = color[2] as u32;
    let ca = color[3] as u32;

    for dst_y in y_start..y_end {
        let src_y = (dst_y - glyph_y) as usize + ay;
        if src_y >= atlas_side {
            continue;
        }
        let atlas_row = src_y * atlas_side;
        let buf_row = (dst_y as usize) * stride;
        for dst_x in x_start..x_end {
            let src_x = (dst_x - glyph_x) as usize + ax;
            if src_x >= atlas_side {
                continue;
            }
            let m = atlas[atlas_row + src_x] as u32;
            if m == 0 {
                continue;
            }
            let a = (m * ca + 127) / 255;
            if a == 0 {
                continue;
            }
            let pr = (r * a + 127) / 255;
            let pg = (g * a + 127) / 255;
            let pb = (b * a + 127) / 255;
            let src = [pr as u8, pg as u8, pb as u8, a as u8];
            let idx = buf_row + (dst_x as usize);
            buf[idx] = blend_premul_over(src, buf[idx]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_text_color(
    buf: &mut [u32],
    buf_w: i32,
    buf_h: i32,
    glyph_x: i32,
    glyph_y: i32,
    gw: i32,
    gh: i32,
    atlas: &[u8],
    atlas_side: usize,
    ax: usize,
    ay: usize,
) {
    let stride = buf_w as usize;
    let x_start = glyph_x.max(0);
    let y_start = glyph_y.max(0);
    let x_end = (glyph_x + gw).min(buf_w);
    let y_end = (glyph_y + gh).min(buf_h);
    if x_end <= x_start || y_end <= y_start {
        return;
    }
    for dst_y in y_start..y_end {
        let src_y = (dst_y - glyph_y) as usize + ay;
        if src_y >= atlas_side {
            continue;
        }
        let atlas_row = src_y * atlas_side * 4;
        let buf_row = (dst_y as usize) * stride;
        for dst_x in x_start..x_end {
            let src_x = (dst_x - glyph_x) as usize + ax;
            if src_x >= atlas_side {
                continue;
            }
            let off = atlas_row + src_x * 4;
            let r = atlas[off];
            let g = atlas[off + 1];
            let b = atlas[off + 2];
            let a = atlas[off + 3];
            if a == 0 {
                continue;
            }
            let src = [r, g, b, a];
            let idx = buf_row + (dst_x as usize);
            buf[idx] = blend_premul_over(src, buf[idx]);
        }
    }
}
