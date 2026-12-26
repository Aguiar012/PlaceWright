// The interface in the world: a layer's plane under the world's light, haze and tone curve.
//
// `globals.wgsl`, `lit.wgsl` and `local_lights.wgsl` are put before this file, their bind
// group moved to 3, and then `gui.wgsl`.

// How bright a colour that takes no light of the world is, before the tone curve, so that
// it shows near the colour it is. Fitted to Studio.
const UNLIT: f32 = 1.55;

// The world's light on a flat thing at a point, turned as `normal`.
fn light_on(world: vec3<f32>, normal: vec3<f32>, to_eye: vec3<f32>, pixel: vec2<f32>) -> vec3<f32> {
    let facing = max(dot(normal, globals.towards_light.xyz), 0.0);
    var share = 0.0;
    var open = vec3<f32>(1.0);
    if facing > 0.0 {
        share = lit_share(world, normal, facing, ahead_of_eye(world), false);
        open = mix(SHADE_KEEPS, vec3<f32>(1.0), share);
    }
    let around = all_round(world, normal);
    let everywhere = around.rgb + sky_light(normal) * (globals.surface.x * around.a);
    return globals.light.rgb * (facing * share)
        + everywhere * open
        + local_light(world, normal, to_eye, 1.0, pixel).light;
}

@fragment
fn fragment_in_world(in: Corner) -> @location(0) vec4<f32> {
    let shown = painted(in);
    let own = decode_srgb(shown.rgb);
    let world = view.origin.xyz + view.right.xyz * in.at.x + view.down.xyz * in.at.y;
    let to_eye = way_to_eye(world);
    let distance = length(to_eye);
    let over = view.how.z > 0.5;

    var light = vec3<f32>(0.0);
    let influence = view.light.w;
    if influence > 0.0 {
        let across = normalize(cross(view.down.xyz, view.right.xyz));
        let normal = across * select(-1.0, 1.0, dot(across, to_eye) >= 0.0);
        light = light_on(world, normal, to_eye / max(distance, 0.0001), in.position.xy);
    }
    var rgb: vec3<f32>;
    if over {
        let lit = tonemap(own * light * globals.eye.w);
        rgb = mix(own * view.light.rgb, lit, influence);
    } else {
        let left = own * mix(view.light.rgb * UNLIT, light, influence);
        let clear = through_haze(distance);
        rgb = tonemap(mix(haze_light(-to_eye), left, clear) * globals.eye.w);
    }
    return vec4<f32>(to_target(rgb) * shown.a, shown.a);
}
