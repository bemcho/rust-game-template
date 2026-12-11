//! The ground fog and cloud pass: a fullscreen raymarch over the fog field and through the
//! clouds aloft, drawn over the opaque scene and the sky before post-processing. It uses the
//! view's own bindings, so the fog is lit by the sun and the moon through the atmosphere and
//! shadowed by their cascades. The fragment is the game's own (it imports the library in
//! `plugin/fog/*.wesl`) or the crate's default.
//!
//! This is Bevy's render internals (`Core3d`, `MeshViewBindGroup`, `ViewKeyCache`,
//! `MeshPipelineViewLayouts`, `FullscreenShader`): every Bevy upgrade comes here first.

use bevy::asset::{AssetPath, embedded_path};
use bevy::camera::{MainPassResolutionOverride, Viewport};
use bevy::core_pipeline::{Core3dSystems, FullscreenShader, schedule::Core3d};
use bevy::pbr::{
    MeshPipelineSystems, MeshPipelineViewLayoutKey, MeshPipelineViewLayouts, MeshViewBindGroup,
    ViewKeyCache,
};
use bevy::prelude::*;
use bevy::render::{
    Render, RenderApp, RenderStartup, RenderSystems,
    camera::ExtractedCamera,
    diagnostic::RecordDiagnostics,
    extract_component::{
        ComponentUniforms, DynamicUniformIndex, ExtractComponentPlugin, UniformComponentPlugin,
    },
    extract_resource::ExtractResourcePlugin,
    render_asset::RenderAssets,
    render_resource::{
        BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BlendComponent,
        BlendFactor, BlendOperation, BlendState, CachedRenderPipelineId, ColorTargetState,
        ColorWrites, FilterMode, FragmentState, LoadOp, Operations, PipelineCache,
        RenderPassColorAttachment, RenderPassDescriptor, RenderPipelineDescriptor, Sampler,
        SamplerBindingType, SamplerDescriptor, ShaderStages, SpecializedRenderPipeline,
        SpecializedRenderPipelines, StoreOp, TextureFormat, TextureSampleType, VertexState,
        binding_types::{
            sampler, texture_2d, texture_depth_2d, texture_depth_2d_multisampled, uniform_buffer,
        },
    },
    renderer::{RenderContext, RenderDevice, ViewQuery},
    texture::{FallbackImage, GpuImage},
    view::{ExtractedView, Msaa, ViewDepthStencilTexture, ViewTarget},
};

use super::fog_component::{FogField, FogFragment, FogOverlay, GroundFog};

/// Adds the pass to the render world: the extraction of [`GroundFog`], [`FogField`] and
/// [`FogOverlay`], the pipeline, its specialization and the draw. `AtmosPlugin` adds it when
/// its `fog` is set; with no `RenderApp` (a headless app) it does nothing.
pub struct FogRenderPlugin {
    /// The fragment shader the pass draws with.
    pub fragment: FogFragment,
}

impl Plugin for FogRenderPlugin {
    fn build(&self, app: &mut App) {
        if app.get_sub_app(RenderApp).is_none() {
            return;
        }
        app.add_plugins((
            ExtractComponentPlugin::<GroundFog>::default(),
            UniformComponentPlugin::<GroundFog>::default(),
            ExtractResourcePlugin::<FogField>::default(),
            ExtractResourcePlugin::<FogOverlay>::default(),
        ));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .insert_resource(FragmentPath(fragment_path(self.fragment)))
            .init_resource::<SpecializedRenderPipelines<GroundFogPipeline>>()
            .add_systems(RenderStartup, init_pipeline.after(MeshPipelineSystems))
            .add_systems(Render, specialize_pipelines.in_set(RenderSystems::Prepare))
            .add_systems(
                Core3d,
                draw_ground_fog
                    .after(Core3dSystems::MainPass)
                    .before(Core3dSystems::EarlyPostProcess),
            );
    }
}

/// The asset path of the fragment: the game's own, or the crate's default, which
/// `AtmosPlugin` embeds.
fn fragment_path(fragment: FogFragment) -> AssetPath<'static> {
    match fragment {
        FogFragment::Default => AssetPath::from_path_buf(embedded_path!("fog/fog.wesl"))
            .with_source("embedded")
            .into_owned(),
        FogFragment::Path(path) => AssetPath::from(path),
    }
}

/// Where the render world loads the fragment from.
#[derive(Resource)]
struct FragmentPath(AssetPath<'static>);

/// The bind group's six entries, in the order the shader's group 1 declares them
/// (`plugin/fog/types.wesl`): the uniform, the depth buffer (multisampled or not), the field
/// and its sampler, and the overlay and its sampler. A game's own fragment binds the same.
pub fn layout_entries(multisampled: bool) -> BindGroupLayoutEntries<6> {
    let depth = if multisampled {
        texture_depth_2d_multisampled()
    } else {
        texture_depth_2d()
    };
    BindGroupLayoutEntries::sequential(
        ShaderStages::FRAGMENT,
        (
            uniform_buffer::<GroundFog>(true),
            depth,
            texture_2d(TextureSampleType::Float { filterable: true }),
            sampler(SamplerBindingType::Filtering),
            texture_2d(TextureSampleType::Float { filterable: true }),
            sampler(SamplerBindingType::Filtering),
        ),
    )
}

#[derive(Resource)]
struct GroundFogPipeline {
    view_layouts: MeshPipelineViewLayouts,
    /// Without and with a multisampled depth buffer.
    layouts: [BindGroupLayoutDescriptor; 2],
    vertex: VertexState,
    shader: Handle<Shader>,
    sampler: Sampler,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GroundFogKey {
    view: MeshPipelineViewLayoutKey,
    target: TextureFormat,
}

#[derive(Component)]
struct GroundFogPipelineId(CachedRenderPipelineId);

fn init_pipeline(
    mut commands: Commands,
    view_layouts: Res<MeshPipelineViewLayouts>,
    server: Res<AssetServer>,
    fullscreen: Res<FullscreenShader>,
    device: Res<RenderDevice>,
    fragment: Res<FragmentPath>,
) {
    let layout = |multisampled: bool| {
        BindGroupLayoutDescriptor::new("ground_fog_layout", &layout_entries(multisampled))
    };
    commands.insert_resource(GroundFogPipeline {
        view_layouts: view_layouts.clone(),
        layouts: [layout(false), layout(true)],
        vertex: fullscreen.to_vertex_state(),
        shader: server.load(fragment.0.clone()),
        sampler: device.create_sampler(&SamplerDescriptor {
            label: Some("ground_fog_field_sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
    });
}

impl SpecializedRenderPipeline for GroundFogPipeline {
    type Key = GroundFogKey;

    fn specialize(&self, key: Self::Key) -> RenderPipelineDescriptor {
        let multisampled = key.view.contains(MeshPipelineViewLayoutKey::MULTISAMPLED);
        let mut shader_defs = vec!["SHADOW_FILTER_METHOD_HARDWARE_2X2".into()];
        if multisampled {
            shader_defs.push("MULTISAMPLED".into());
        }
        if key.view.contains(MeshPipelineViewLayoutKey::ATMOSPHERE) {
            shader_defs.push("ATMOSPHERE".into());
        }
        RenderPipelineDescriptor {
            label: Some("ground_fog_pipeline".into()),
            layout: vec![
                self.view_layouts.get_view_layout(key.view).main_layout,
                self.layouts[usize::from(multisampled)].clone(),
            ],
            vertex: self.vertex.clone(),
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                shader_defs,
                // Premultiplied: fog light plus the scene times transmittance.
                targets: vec![Some(ColorTargetState {
                    format: key.target,
                    blend: Some(BlendState {
                        color: BlendComponent {
                            src_factor: BlendFactor::One,
                            dst_factor: BlendFactor::OneMinusSrcAlpha,
                            operation: BlendOperation::Add,
                        },
                        alpha: BlendComponent {
                            src_factor: BlendFactor::Zero,
                            dst_factor: BlendFactor::One,
                            operation: BlendOperation::Add,
                        },
                    }),
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

fn specialize_pipelines(
    mut commands: Commands,
    cache: Res<PipelineCache>,
    mut pipelines: ResMut<SpecializedRenderPipelines<GroundFogPipeline>>,
    pipeline: Res<GroundFogPipeline>,
    view_keys: Res<ViewKeyCache>,
    views: Query<(Entity, &ExtractedView), With<GroundFog>>,
) {
    for (entity, view) in &views {
        let Some(key) = view_keys.get(&view.retained_view_entity) else {
            continue;
        };
        let key = GroundFogKey {
            view: (*key).into(),
            target: view.target_format,
        };
        let id = pipelines.specialize(&cache, &pipeline, key);
        commands.entity(entity).insert(GroundFogPipelineId(id));
    }
}

/// What the fog pass needs from each view. An upscaler renders the main pass,
/// and so the fog, into the top-left `MainPassResolutionOverride` of the
/// view's textures.
type FogView = (
    &'static ExtractedCamera,
    Option<&'static MainPassResolutionOverride>,
    &'static ViewTarget,
    &'static ViewDepthStencilTexture,
    &'static MeshViewBindGroup,
    &'static GroundFogPipelineId,
    &'static DynamicUniformIndex<GroundFog>,
    &'static Msaa,
);

fn draw_ground_fog(
    view: ViewQuery<FogView>,
    cache: Res<PipelineCache>,
    pipeline: Res<GroundFogPipeline>,
    uniforms: Res<ComponentUniforms<GroundFog>>,
    (field, overlay): (Option<Res<FogField>>, Option<Res<FogOverlay>>),
    (images, fallback): (Res<RenderAssets<GpuImage>>, Res<FallbackImage>),
    mut ctx: RenderContext,
) {
    let (camera, render_size, target, depth, view_bind_group, pipeline_id, uniform_index, msaa) =
        view.into_inner();
    // A game's overlay waits until its image is on the GPU; with none, one white texel.
    let overlay = match overlay {
        Some(overlay) => images.get(&overlay.0),
        None => Some(&fallback.d2),
    };
    let (Some(render_pipeline), Some(uniform), Some(field), Some(overlay), Some(depth)) = (
        cache.get_render_pipeline(pipeline_id.0),
        uniforms.uniforms().binding(),
        field.and_then(|field| images.get(&field.0)),
        overlay,
        depth.attachment.depth_stencil_views().depth_only_view(),
    ) else {
        return;
    };
    let multisampled = *msaa != Msaa::Off;
    let bind_group = ctx.render_device().create_bind_group(
        "ground_fog_bind_group",
        &cache.get_bind_group_layout(&pipeline.layouts[usize::from(multisampled)]),
        &BindGroupEntries::sequential((
            uniform,
            depth,
            &field.texture_view,
            &pipeline.sampler,
            &overlay.texture_view,
            &overlay.sampler,
        )),
    );
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let span = diagnostics.time_span(ctx.command_encoder(), "ground_fog");
    {
        let mut pass = ctx
            .command_encoder()
            .begin_render_pass(&RenderPassDescriptor {
                label: Some("ground_fog_pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target.main_texture_view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        if let Some(viewport) =
            Viewport::from_viewport_and_override(camera.viewport.as_ref(), render_size)
        {
            pass.set_viewport(
                viewport.physical_position.x as f32,
                viewport.physical_position.y as f32,
                viewport.physical_size.x as f32,
                viewport.physical_size.y as f32,
                viewport.depth.start,
                viewport.depth.end,
            );
        }
        pass.set_pipeline(render_pipeline);
        pass.set_bind_group(0, &view_bind_group.main, &view_bind_group.main_offsets);
        pass.set_bind_group(1, &bind_group, &[uniform_index.index()]);
        pass.draw(0..3, 0..1);
    }
    span.end(ctx.command_encoder());
}

#[cfg(test)]
mod tests {
    use bevy::app::SubApp;
    use bevy::render::render_resource::{BindingType, BufferBindingType};

    use super::*;
    use crate::fog::FogLook;
    use crate::plugin::{Atmos, AtmosPlugin, FogPass};

    /// The kinds of the six entries, as the test of the shader reads them from naga.
    fn kinds(multisampled: bool) -> Vec<&'static str> {
        layout_entries(multisampled)
            .iter()
            .map(|entry| match entry.ty {
                BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    ..
                } => "uniform",
                BindingType::Texture {
                    sample_type: TextureSampleType::Depth,
                    multisampled: true,
                    ..
                } => "depth_multisampled",
                BindingType::Texture {
                    sample_type: TextureSampleType::Depth,
                    multisampled: false,
                    ..
                } => "depth",
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    multisampled: false,
                    ..
                } => "texture",
                BindingType::Sampler(SamplerBindingType::Filtering) => "sampler",
                _ => "other",
            })
            .collect()
    }

    fn app_with(fog: Option<FogPass>) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Shader>()
            .add_plugins(AtmosPlugin {
                fog,
                ..AtmosPlugin::new(Atmos::default())
            });
        app
    }

    fn pass() -> FogPass {
        FogPass {
            fragment: FogFragment::Default,
            look: FogLook::default(),
        }
    }

    #[test]
    fn the_pass_is_registered_only_when_asked() {
        // A headless app has no render world: asking for the fog adds the feed and no panic.
        let mut headless = app_with(Some(pass()));
        headless.update();
        assert!(headless.get_sub_app(RenderApp).is_none());

        // With one, only a fog pass puts its pipelines in it.
        for (fog, expected) in [(None, false), (Some(pass()), true)] {
            let mut app = App::new();
            app.insert_sub_app(RenderApp, SubApp::new());
            app.add_plugins((MinimalPlugins, AssetPlugin::default()))
                .init_asset::<Shader>()
                .add_plugins(AtmosPlugin {
                    fog,
                    ..AtmosPlugin::new(Atmos::default())
                });
            let render = app.sub_app(RenderApp).world();
            assert_eq!(
                render.contains_resource::<SpecializedRenderPipelines<GroundFogPipeline>>(),
                expected,
                "fog: {fog:?}"
            );
            assert_eq!(render.contains_resource::<FragmentPath>(), expected);
        }
    }

    #[test]
    fn the_layout_has_six_entries_in_the_shaders_order() {
        let order = [
            "uniform", "depth", "texture", "sampler", "texture", "sampler",
        ];
        assert_eq!(kinds(false), order);
        let mut multisampled = order;
        multisampled[1] = "depth_multisampled";
        assert_eq!(kinds(true), multisampled);
        for (binding, entry) in layout_entries(false).iter().enumerate() {
            assert_eq!(entry.binding as usize, binding);
            assert_eq!(entry.visibility, ShaderStages::FRAGMENT);
        }
    }

    #[test]
    fn the_default_fragment_is_loaded_from_where_it_is_embedded() {
        assert_eq!(
            fragment_path(FogFragment::Default).to_string(),
            "embedded://gt_atmos/plugin/fog/fog.wesl"
        );
        assert_eq!(
            fragment_path(FogFragment::Path("shaders/fog.wesl")).to_string(),
            "shaders/fog.wesl"
        );
    }
}
