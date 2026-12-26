//! The passes that draw what casts shadows into the shadow maps.

use crate::device::draw::{Mark, Timed};
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::frame::plan::INSTANCE_FLOATS;
use crate::lighting::shadow::{self, Casters, Drawn, Moves, Redraw};
use crate::lighting::shadow_maps::SHADOW_SIZE;
use crate::lighting::{keys, local_lights};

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
        let Some((shadow_pipeline, clear_pipeline)) = self.shadow.get() else {
            return;
        };
        let (instances, shadow_draws) = (&self.planned.plan.instances, &self.planned.shadow_draws);
        let blocks = |map: &shadow::Cascade| {
            let maps = std::slice::from_ref(map);
            let found = shadow::casts(instances, INSTANCE_FLOATS, shadow_draws, maps, SHADOW_SIZE);
            found.into_iter().flatten().collect()
        };
        let casters = Casters {
            ground: self.terrain.ground_moves(),
            meshes: self.models.moves(),
            all: self.planned.casters_key,
            blocks: &blocks,
        };
        for ((map, held), drawn) in maps
            .iter()
            .zip(&self.shadow_maps[first..])
            .zip(&mut self.drawn_maps[first..])
        {
            // A map is drawn again only where what it would show has changed.
            let (redraw, now) = Drawn::follow(drawn.as_ref(), map, &casters, SHADOW_SIZE);
            *drawn = Some(now);
            let parts = match redraw {
                Redraw::Nothing => continue,
                Redraw::All => Vec::new(),
                Redraw::Parts(parts) => parts,
            };
            held.send(&self.queue, &map.matrix);
            let mut pass = held.pass(encoder, "shadow map", !parts.is_empty(), timed(false));
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &held.group, &[]);
            // Only the parts are cleared and drawn, and only what can reach each.
            let reaches = parts.iter().map(|part| {
                let reach = shadow::part_matrix(&map.matrix, SHADOW_SIZE, *part);
                (Some(*part), reach)
            });
            let whole = parts.is_empty().then_some((None, map.matrix));
            for (part, reach) in reaches.chain(whole) {
                if let Some([x, y, width, height]) = part {
                    pass.set_scissor_rect(x, y, width, height);
                    pass.set_pipeline(clear_pipeline);
                    pass.draw(0..3, 0..1);
                }
                if !shadow_draws.is_empty() {
                    pass.set_pipeline(shadow_pipeline);
                    pass.set_vertex_buffer(0, self.mesh.slice(..));
                    pass.set_vertex_buffer(1, self.instances.slice(..));
                }
                for (vertices, instances) in shadow_draws {
                    pass.draw(vertices.clone(), instances.clone());
                }
                mark(&mut pass, "shadow: blocks");
                self.models.cast(&mut pass, &reach, map.texel / 2.0);
                mark(&mut pass, "shadow: models");
                self.terrain.cast(&mut pass, &reach);
                mark(&mut pass, "shadow: terrain");
            }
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
        let Some((shadow_pipeline, _)) = self.shadow.get() else {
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
            let mut pass = held.pass(encoder, "light shadow map", false, timed(false));
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &held.group, &[]);
            pass.set_pipeline(shadow_pipeline);
            pass.set_vertex_buffer(0, self.mesh.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (vertices, instances) in blocks {
                pass.draw(vertices, instances);
            }
            self.models.cast(&mut pass, &map.matrix, 0.0);
            self.terrain.cast(&mut pass, &map.matrix);
            mark(&mut pass, "light shadows");
        }
    }
}
