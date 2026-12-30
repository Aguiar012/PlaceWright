# Custom meshes

Part of the [headless core design](../core-design.md): reading mesh files, and drawing the parts that show them. The rest of the renderer is in [rendering.md](rendering.md). [The meshes place](../meshes-place.md) is the fixture for it.

## Reading a mesh file

`placewright_mesh::read(bytes)` gives a `Mesh`: vertices with a position, a normal, image coordinates and a colour; triangles; and, for a mesh that bends, its bones and up to four of them for each vertex. The triangles of each lesser level of detail, which share the vertices, are kept apart in `lesser`.

The bytes are read as the [public community write-up](https://devforum.roblox.com/t/roblox-filemesh-format-specification/326114) describes them and as the files themselves show, and the compressed part of version 7 as the public [Draco specification](https://google.github.io/draco/spec/) does.

| Version | Laid out as | Tested on |
|---|---|---|
| 1.00, 1.01 | Text, a corner at a time | Files written by hand |
| 2.00 | A header, vertices of 36 or 40 bytes, triangles | Real files |
| 3.00, 3.01 | As 2, with levels of detail | Files written by hand |
| 4.00, 4.01, 5.00 | As 3, with a skeleton. What moves a face in 5 is [not read](#faces) | Real files of 4.01 |
| 6.00 | Named chunks, one after another; one not known is passed over | Files written by hand |
| 7.00 | As 6, the mesh compressed with Draco: triangles in order, attributes plain, as whole numbers or quantized | Real files |

Any other version, and Draco's EdgeBreaker, metadata and octahedral normals, are refused by name. Every count is held to the bytes left or to the most a mesh may have (4 million vertices or triangles, 8 Draco attributes) before anything is made for it, and a damaged file is an error and never a panic.

`Mesh::posed(&Pose)` moves the vertices to where the bones are now. A bone the pose does not name keeps its place on its parent.

## Faces

A `Mesh` may have a `face`: where its bones go for each of the 50 controls of a `FaceControls` at its full, and for a combination of two or three. A script gives them to an [`EditableMesh`](solid-modelling.md#editablemesh), whose reference is public.

- **From a file they are not read.** The one public description of how versions 5 and up keep them is the write-up above, whose author says in its thread that it was reverse engineered.
- A mesh of ours that has them is written as version 4.00 with a block of our own after it, `placewright-face 1`, which no other reader looks at.
- The scene reads the `FaceControls` in a head, each held to 0 to 1, and gives them in the `Pose`. A `Bone` in the part wins over the face for its own bone.

**Proposed**, because the public pages do not say how poses are mixed:

- The moves and turns of the poses are added, each by its control's number.
- A combination adds how far its pose is from the sum of its controls' own, by the product of their numbers.

## From the tree

`placewright-scene` gives a block a `Model` in these cases:

- **A `MeshPart` with `MeshContent`**: `Fit::Fill`, the mesh stretched so its box is the part's `Size`. One that shows an [`EditableMesh`](solid-modelling.md#editablemesh) is `Fit::Times`, at the scale it was made at. The `Bone`s in the part, by name, are its pose: each `CFrame` on what holds it, moved by its `Transform`. A creature of several meshes has one skeleton, in one of its parts, often a root part with no mesh: a bone of a mesh that the part has no `Bone` for goes with the one of its name in another part of the same `Model` (`parts::lent`), wherever that part now is. The two must be joined, straight or through other parts, by a weld, a motor, a `WeldConstraint`, a `RigidConstraint`, an `AnimationConstraint`, a `BallSocketConstraint` or a `HingeConstraint`; a model inside the model is one of its own, as Roblox [says](https://devforum.roblox.com/t/skinned-meshparts-are-live/831011). **Proposed:** a joint that is off still counts, of two bones of one name the one fewer joints away wins, and parts loose in `Workspace` lend nothing. A bone of the mesh that has the name of a part joined to this one goes with that part (`parts::jointed`): a file made for a body names its bones after the limbs, and Studio [makes a `Bone` only for a joint with no part of its name](https://devforum.roblox.com/t/skinned-meshparts-are-live/831011). So the skin of an elbow or a knee follows the limbs on both sides and stays closed as it bends. The bones of a file hang from its root bone, for which a body's root part often has a `Bone` that is lent to every limb: a bone named as a limb goes with that limb all the same, also while the joints near it are at rest, and never with the root. Parts up to two joints away are looked at, held by a `Motor6D` or an `AnimationConstraint`. **Proposed:** how many joints. `DoubleSided` shows the backs of faces.
- **A `SpecialMesh` of type `FileMesh` with `MeshContent`**: `Fit::Times`, at its own size times `Scale`, moved by `Offset`, whatever the part's `Size`. Its image is multiplied by `VertexColor`.

What is over it is a `Skin`. A `SurfaceAppearance` in the part gives it, with its colour, normal, roughness and metalness images, `AlphaMode` and `Color`; without one, the part's `TextureContent` does, laid over the part's colour. The colours of a mesh's vertices are multiplied in, but not under a `SurfaceAppearance`, as in Studio. A mesh with neither is drawn in the part's colour and material.

A part of any other shape is drawn as a mesh made here (`scene/src/parts/made.rs`, its name begins `made:`) where a block cannot show what it asks: a truss, the ramps of a `SpecialMesh`, a `MaterialVariant`, and a decal with maps or hard pixels.

## Loading

The `ImageFeed` asks for each mesh and image as a picture first names it, and has it read and decoded on the host's `Runner` where there is one, half the machine's threads at most, so the window's thread does not wait. A browser has it done by [helpers](browser-client.md#helpers). An image wanted as two things is fetched once. Where the pack has them, a mesh with its lesser levels made and an image in blocks are [read as they are](../packs.md#ready-forms).

- A part is not drawn until its mesh has come, nor, where an image cuts it out, until that has. **Proposed.**
- A mesh that cannot be had is warned of once and its part drawn as its box. **Proposed.** An image that cannot be had is left out.
- What a script puts in the place of something else counts on being drawn at once, so it goes before all else. A mesh the running game makes is read in the frame that first shows it, up to 1 MiB of them a frame, and is given with the fitted meshes whatever the budget; its lesser levels of detail follow. **Proposed.**
- Work sent to another thread or a helper does not wait for the frame's budget, as sending it takes no time worth counting. The meshes a garment is fitted by are read as they come, up to 1 MiB of them a frame with those above. A script gives a new look a time to be fitted in before it shows it, as Roblox takes one, so a fit must not wait for turns. **Proposed.**
- Of what has come, what garments are fitted by goes first, then meshes, then images, and no number of images waiting keeps a mesh from being taken from the loader.
- Images over meshes are held at 1024 pixels a side at most, roughness and metalness at 512. **Proposed.**
- The smaller copies of an image that cuts out keep the share of it that shows, so leaves do not thin out with distance.

## Drawing

- `ModelPainter` keeps one vertex and index buffer for each mesh and one copy of each image, whatever the number of parts that show them. Parts alike are drawn as instances in one call.
- **Bending** is done in the vertex shader (`bend.wgsl`): each frame's bones go to the device in one storage buffer, and a mesh's weights are held beside it. A device whose vertex shader can read no storage buffer has the mesh bent on the processor, once for each pose, and kept 120 frames after it was last drawn. `Attached::bent_on_processor` asks for that, and a test holds the two to the same picture. A `Bone` an animation moves changes the pose every frame, so many animated creatures at once cost the processor that work each frame and keep 120 poses each.
- **Images on faces.** A `Decal` or `Texture` is the mesh drawn once more under its image, laid flat along the face's axis over the box of the mesh as it was made, on every point turned towards that face. So one on a creature moves with its skin.
- **Levels of detail.** `RenderFidelity` and how far the camera is from the nearest of the mesh's box choose the level: from 250 studs the middle one of those the file holds, from 500 the least. The [public reference](https://create.roblox.com/docs/reference/engine/enums/RenderFidelity) gives the distances for `Automatic`, and only says that `Performance` is lower: here it is one step lower. **Proposed.** Which file level each of the three is is **Proposed** too. For a mesh of 100 triangles or more whose file holds none, as most do, `placewright_mesh::lesser` makes up to three where it is read, each with about a quarter of the triangles of the one before, and says how far each strays from the full surface. Where the images part, a vertex may be moved across the parting, its images carried on, and half the way it went counts as straying: many meshes have their images in thousands of small pieces. The surface ends at a side where every triangle lies the same way from it: at the rim of a lone card, and just so at that of a leaf made as a front and a back at the same places. Drawing such a rim inwards counts as straying, so leaves keep their size. In a mesh with bones the open edges keep every vertex where it is, since that is where one part of a body meets the next. Of those levels the least is drawn that strays by less than `Detail::mesh_strays` pixels of the picture, half a pixel at the highest [quality level](rendering.md#quality-levels) and twice that for `Performance`, so it is the picture's size and the camera's field of view that decide, and nothing is seen to change. A browser, which has no other thread to make them on, makes none. The sun's shadow is cast by the least made level that strays by less than half a texel of its map, or by the one drawn if that is less; a local light's by the one drawn. A `SpecialMesh` is always drawn in full.
- **What lies close on a body** strays by its place in the world and not by the picture's pixels, at every quality level, or the body would show through it. Hair, hats and other meshes in an accessory, and the limbs of a character, take only a level that strays by 0.01 studs or less (`Fidelity::Close`), whatever their `RenderFidelity`; a mesh with a `WrapTarget` or a `WrapLayer`, and a fitted garment, are drawn in full. **Proposed.**
- A part outside the view is not drawn, nor into a shadow map it cannot cast into. Nor is one so far off that the box round it is under `Detail::mesh_least` pixels across, one at the highest quality level. **Proposed.**
- A pipeline is made when a frame first wants it, through the [runner](rendering.md#the-renderers-start).
- A mesh is shaded by the same source as a block (`shade.wgsl`), so the two look alike in one light, haze and shadow.
- **Alpha.** `Overlay` lays the image over the part's colour. `Transparency` cuts a solid part out where the image's alpha is under a half, its edge smoothed over the picture's samples, and casts a shadow of the same outline; a part with a `Transparency` of its own is blended. `TintMask` says how much of `Color` the image takes. Where it is 64 pixels across or more its depth is drawn first and then only what is left in front is shaded, since leaves lie many deep; a smaller one is drawn once, as its corners cost more than its light. Cutting a solid part out rather than blending it is **Proposed**: it needs no order between leaves.
- **Normal.** The way images run across the surface is worked out from the image coordinates, not read from the file, whose stored tangents are not always along the image.
- **Metal** mirrors the sky's light, sharply where smooth, and blurred into the light round it as it gets rougher.

A mesh is also what its part [collides as](physics.md#meshes).

## Unions

**Proposed**, all of this section.

`placewright_place::make_unions` makes each union of a place into a mesh file as the place is loaded, by the packager and by a host that plays a place file with no pack. It names the mesh `placewright://unions/<hash>` in the union's `Content`, a stored property that reaches the clients, and clears the stored bytes that are then of no use. From there a union is a `MeshPart`: the scene draws it, and [the physics](physics.md#meshes) collides with it.

**Where the shape comes from.** No official page describes how a union is stored. What is public:

- A union keeps the mesh Studio made (`MeshData`, `MeshData2`) scrambled. The layout is known only from [community code](https://github.com/krakow10/rbx_mesh), repeated in [a forum post](https://devforum.roblox.com/t/research-on-csg/3554504), and neither says how it was found. It may be from reverse engineering, so it is not read.
- What it collides as (`PhysicsData`) is [described in part](https://devforum.roblox.com/t/some-info-on-sharedstrings-for-custom-collision-data-meshparts-unions-etc/294588) on the forum, where staff warn that it changes. It is not read.
- The parts it was made of (`ChildData`, `ChildData2`) are a plain binary model file, as [a study of saved files](https://devforum.roblox.com/t/solid-modeling-serialization-format-unofficial-spec/4510356) found by saving places and looking, and as [the public format](https://dom.rojo.space/binary) reads. Its author states that method, so it is within the clean-room rule.

So the parts are read and put together again, by the same [solid modelling](solid-modelling.md) that scripts use.

- A negative is a `NegateOperation`, or a part tagged `rbxNegated` or `rbxNegate`. All the others are united first, or crossed for an `IntersectOperation`, and then the negatives are cut out.
- A union whose parts are in an asset (`Content` names it) has them from the project's assets, as `<id>.rbxm`. Those parts can name assets of their own, unions and meshes, which are taken from there too.
- A solid that is not within 3% or 0.05 studs of the `InitialSize` the file states is thrown away, so a misread is a box and a warning and never a wrong shape.
- A part with a `SpecialMesh`, `CylinderMesh` or `BlockMesh` in it is joined as that looks, with its `Scale` and `Offset`, as measured in Studio: a `Sphere` fills its whole box, and of several meshes the last counts. The types Studio refuses, such as `Head` and `FileMesh`, are refused.
- A union that cannot be made keeps its box. The packager's report and the hosts' warnings name it and say why. The honest way out for the developer is to export the union as a mesh from Studio and use a `MeshPart`.
- Without `UsePartColor` each face has the colour of the part it is from (`Shade::Paint`), the negative's on a cut; with it the part's own (`Shade::None`). `SmoothingAngle` smooths the edges under that angle, in the mesh the [feed](#loading) makes as `<mesh>#smooth=<degrees>`.

## Meshes fitted to others

Layered clothing, what a `WrapDeformer` reshapes and what a `WrapTextureTransfer` lays an image on are meshes the feed makes from others: see [layered clothing](appearance.md#layered-clothing).

## Not drawn

- A material's pattern where an image covers it.
- What is see-through and overlaps itself is drawn in the file's order.
