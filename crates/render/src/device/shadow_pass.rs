//! The passes that draw what casts shadows into the shadow maps.

use crate::device::draw::{Mark, Timed};
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::frame::plan::INSTANCE_FLOATS;
use crate::lighting::shadow::{self, Cascade, Casters, Drawn, Moves, Redraw, Those};
use crate::lighting::shadow_maps::{shadow_pass, Still};
use crate::lighting::{keys, local_lights};
use crate::math::Mat4;

/// How many frames running a map is drawn again in part before what stands still in it gets a map
/// of its own.
const STEADY: u32 = 8;

/// What each map is called where passes are timed: the sun's, and the roofs'.
const SHADOW_NAMES: [&str; 4] = ["shadow 1", "shadow 2", "shadow 3", "roofs"];

/// Draws into each part of a map, or into all of it: `draw` is given what can reach there, and
/// whether it is a part, to which the pass is then held.
fn draw_parts(
    pass: &mut wgpu::RenderPass<'_>,
    (map, size): (&Cascade, u32),
    parts: Option<&[[u32; 4]]>,
    draw: &mut dyn FnMut(&mut wgpu::RenderPass<'_>, &Mat4, bool),
) {
    let Some(parts) = parts else {
        return draw(pass, &map.matrix, false);
    };
    for part in parts {
        let [x, y, width, height] = *part;
        pass.set_scissor_rect(x, y, width, height);
        let reach = shadow::part_matrix(&map.matrix, size, *part);
        draw(pass, &reach, true);
    }
}

impl WgpuRenderer {
    /// Draws the sun's shadow maps and the roofs', those whose shadows have changed.
    /// `maps` are those the frame looks in, after the number of the first of them.
    pub(super) fn draw_sun_shadows(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        (first, maps): (usize, &[shadow::Cascade]),
        timed: &mut Timed<'_, '_>,
        mark: &mut Mark<'_>,
    ) {
        let Some(pipelines) = self.shadow.get() else {
            return;
        };
        let (instances, shadow_draws) = (&self.planned.plan.instances, &self.planned.shadow_draws);
        let size = self.shadow_maps_size;
        let blocks = |map: &shadow::Cascade| {
            let maps = std::slice::from_ref(map);
            let found = shadow::casts(instances, INSTANCE_FLOATS, shadow_draws, maps, size);
            found.into_iter().flatten().collect()
        };
        let blocks_into = |pass: &mut wgpu::RenderPass<'_>| {
            if shadow_draws.is_empty() {
                return;
            }
            pass.set_pipeline(&pipelines.blocks);
            pass.set_vertex_buffer(0, self.mesh.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (vertices, instances) in shadow_draws {
                pass.draw(vertices.clone(), instances.clone());
            }
        };
        let casters = Casters {
            ground: self.terrain.ground_moves(),
            meshes: self.models.moves(),
            all: self.planned.casters_key,
            blocks: &blocks,
        };
        // Where blocks move in every frame, as a character of blocks does, a map of what stands
        // still with them in it would be drawn anew each time.
        if self.blocks_move.follow(self.planned.casters_key) {
            self.stills = Default::default();
        }
        let blocks_move = self.blocks_move.is();
        let still_casters = match blocks_move {
            true => Casters {
                all: 0,
                blocks: &|_| Vec::new(),
                ..casters
            },
            false => casters,
        };
        for (at, map) in maps.iter().enumerate().map(|(at, map)| (first + at, map)) {
            let held = &self.shadow_maps[at];
            // A map is drawn again only where what it would show has changed.
            let was = self.drawn_maps[at].take();
            // The roofs' map, after the sun's, waits for nothing.
            let waits = self.detail.shadow_waits.get(at).copied().unwrap_or(0);
            if was.as_ref().is_some_and(|was| was.is_of(map)) && self.waited[at] < waits {
                self.waited[at] += 1;
                self.drawn_maps[at] = was;
                continue;
            }
            let (redraw, now) = Drawn::follow(was.as_ref(), map, &casters, size, Those::All);
            self.drawn_maps[at] = Some(now);
            let parts = match redraw {
                // It may change in the next frame, and is then drawn at once.
                Redraw::Nothing => continue,
                Redraw::All => {
                    self.stills[at] = None;
                    self.steady[at] = 0;
                    None
                }
                Redraw::Most => {
                    self.steady[at] += 1;
                    None
                }
                Redraw::Parts(parts) => {
                    self.steady[at] += 1;
                    Some(parts)
                }
            };
            self.waited[at] = 0;
            held.send(&self.queue, &map.matrix);
            // Where a map stays and things in it keep moving, what stands still is drawn once.
            if self.steady[at] >= STEADY {
                let still = &mut self.stills[at];
                let was = still.as_ref().map(|still| &still.drawn);
                let (redraw, now) = Drawn::follow(was, map, &still_casters, size, Those::Still);
                let still = match still {
                    Some(still) => {
                        still.drawn = now;
                        still
                    }
                    None => still.insert(Still::new(&self.device, &pipelines.still, size, now)),
                };
                let parts = match redraw {
                    Redraw::Nothing => None,
                    Redraw::All | Redraw::Most => Some(None),
                    Redraw::Parts(parts) => Some(Some(parts)),
                };
                if let Some(parts) = parts {
                    let keep = parts.is_some();
                    let label = "still shadow map";
                    let mut pass =
                        shadow_pass(encoder, label, &still.view, keep, timed(label, false));
                    mark(&mut pass, "between passes");
                    pass.set_bind_group(0, &held.group, &[]);
                    draw_parts(
                        &mut pass,
                        (map, size),
                        parts.as_deref(),
                        &mut |pass, reach, part| {
                            if part {
                                pass.set_pipeline(&pipelines.clear);
                                pass.draw(0..3, 0..1);
                            }
                            if !blocks_move {
                                blocks_into(pass);
                            }
                            self.models.cast(pass, reach, map.texel / 2.0, Those::Still);
                            self.terrain.cast(pass, reach);
                        },
                    );
                    mark(&mut pass, "shadow: still");
                }
            }
            let still = self.stills[at].as_ref();
            let name = SHADOW_NAMES[at];
            let mut pass = held.pass(encoder, "shadow map", parts.is_some(), timed(name, false));
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &held.group, &[]);
            draw_parts(
                &mut pass,
                (map, size),
                parts.as_deref(),
                &mut |pass, reach, part| {
                    if let Some(still) = still {
                        pass.set_pipeline(&pipelines.copy);
                        pass.set_bind_group(1, &still.group, &[]);
                        pass.draw(0..3, 0..1);
                        if blocks_move {
                            blocks_into(pass);
                        }
                        let moving = Those::Restless;
                        self.models.cast(pass, reach, map.texel / 2.0, moving);
                        mark(pass, "shadow: moving");
                        return;
                    }
                    if part {
                        pass.set_pipeline(&pipelines.clear);
                        pass.draw(0..3, 0..1);
                    }
                    blocks_into(pass);
                    mark(pass, "shadow: blocks");
                    self.models.cast(pass, reach, map.texel / 2.0, Those::All);
                    mark(pass, "shadow: models");
                    self.terrain.cast(pass, reach);
                    mark(pass, "shadow: terrain");
                },
            );
        }
    }

    /// Draws the shadow maps of the lights in the world, those whose shadows have
    /// changed.
    pub(super) fn draw_light_shadows(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        maps: &[local_lights::Map],
        timed: &mut Timed<'_, '_>,
        mark: &mut Mark<'_>,
    ) {
        let Some(pipelines) = self.shadow.get() else {
            return;
        };
        let (instances, shadow_draws) = (&self.planned.plan.instances, &self.planned.shadow_draws);
        for map in maps {
            let (blocks, blocks_key) =
                local_lights::casters(instances, INSTANCE_FLOATS, shadow_draws, map);
            let models = self.models.cast_key(map.middle, map.range);
            let ground = self.terrain.ground_moves().map_or(u64::MAX, Moves::now);
            let key = keys::key([blocks_key, models, ground]);
            if !self.local_lights.changed(map.layer, key) {
                continue;
            }
            let held = &self.local_lights.layers[map.layer];
            held.send(&self.queue, &map.matrix);
            let mut pass = held.pass(
                encoder,
                "light shadow map",
                false,
                timed("light shadows", false),
            );
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &held.group, &[]);
            pass.set_pipeline(&pipelines.blocks);
            pass.set_vertex_buffer(0, self.mesh.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (vertices, instances) in blocks {
                pass.draw(vertices, instances);
            }
            self.models.cast(&mut pass, &map.matrix, 0.0, Those::All);
            self.terrain.cast(&mut pass, &map.matrix);
            mark(&mut pass, "light shadows");
        }
    }
}
