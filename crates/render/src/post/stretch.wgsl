// The picture drawn smaller than it is shown, stretched over the whole target and
// sharpened.
//
// `cover.wgsl` is put before this file. The picture is read, and the target written, as
// the numbers they are stored as: in even steps to the eye, where a mix or a sharpening
// of plain light would make dark edges thick and bright ones thin.
//
// The curve through the 16 pixels about a point is Catmull and Rom's cubic, taken with
// few reads by having the sampler mix neighbours in the cubic's own proportion (Sigg and
// Hadwiger, "Fast Third-Order Texture Filtering", GPU Gems 2, 2005), and without the four
// corners, which weigh next to nothing. How much further it is taken from a plain mix is
// set by how much room the contrast there leaves, as contrast-adaptive sharpening does.
// Nothing comes out brighter or darker than the four pixels around it, so no edge rings.

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var picture_sampler: sampler;

// How far past the cubic an edge with all its room is taken, as a share of how far the
// cubic is from a plain mix.
const SHARPENING: f32 = 1.0;

// How far apart two numbers of a picture are that look alike.
const LEAST_SEEN: f32 = 2.5 / 255.0;

@fragment
fn fragment(in: Corner) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(picture));
    let at = in.uv * size - 0.5;
    let first = floor(at);
    let f = at - first;

    // The four around the point.
    let least = vec2<i32>(0);
    let most = vec2<i32>(size) - 1;
    let low = clamp(vec2<i32>(first), least, most);
    let high = clamp(vec2<i32>(first) + 1, least, most);
    let a = textureLoad(picture, low, 0).rgb;
    let b = textureLoad(picture, vec2<i32>(high.x, low.y), 0).rgb;
    let c = textureLoad(picture, vec2<i32>(low.x, high.y), 0).rgb;
    let d = textureLoad(picture, high, 0).rgb;
    let mixed = mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
    let darkest = min(min(a, b), min(c, d));
    let brightest = max(max(a, b), max(c, d));

    // The rest can only bring out what differs among the four, which over most of a picture is
    // nothing that shows.
    if all(brightest - darkest < vec3<f32>(LEAST_SEEN)) {
        return vec4<f32>(mixed, 1.0);
    }

    // What each of four pixels in a row weighs, the middle two together.
    let before = f * (-0.5 + f * (1.0 - 0.5 * f));
    let third = f * (0.5 + f * (2.0 - 1.5 * f));
    let middle = 1.0 + f * f * (-2.5 + 1.5 * f) + third;
    let after = f * f * (-0.5 + 0.5 * f);
    let from_before = (first - 0.5) / size;
    let from_middle = (first + 0.5 + third / middle) / size;
    let from_after = (first + 2.5) / size;
    let weights = array<f32, 5>(
        middle.x * middle.y,
        before.x * middle.y,
        after.x * middle.y,
        middle.x * before.y,
        middle.x * after.y,
    );
    var cubic = read(from_middle) * weights[0];
    cubic += read(vec2<f32>(from_before.x, from_middle.y)) * weights[1];
    cubic += read(vec2<f32>(from_after.x, from_middle.y)) * weights[2];
    cubic += read(vec2<f32>(from_middle.x, from_before.y)) * weights[3];
    cubic += read(vec2<f32>(from_middle.x, from_after.y)) * weights[4];
    cubic /= weights[0] + weights[1] + weights[2] + weights[3] + weights[4];

    let room = min(darkest.g, 1.0 - brightest.g) / max(brightest.g, 0.001);
    let further = SHARPENING * sqrt(clamp(room, 0.0, 1.0));
    let sharp = cubic + (cubic - mixed) * further;
    return vec4<f32>(clamp(sharp, darkest, brightest), 1.0);
}

fn read(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(picture, picture_sampler, uv, 0.0).rgb;
}
