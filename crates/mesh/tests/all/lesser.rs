//! Lesser levels of detail made for a mesh that has none.

use placewright_mesh::{make_lesser, Bone, Frame, Mesh, Vertex};

/// A square sheet of `side` by `side` squares two studs wide, whose height `high` gives,
/// its images parted down the middle.
fn sheet(side: u32, high: impl Fn(f32, f32) -> f32) -> Mesh {
    let mut mesh = Mesh::default();
    let half = side / 2;
    // The column in the middle is there twice, once for each side's part of the image.
    let columns: Vec<(u32, f32)> = (0..=half)
        .map(|x| (x, 0.0))
        .chain((half..=side).map(|x| (x, 0.5)))
        .collect();
    let wide = columns.len() as u32;
    for z in 0..=side {
        for &(x, shift) in &columns {
            let at = [x, z].map(|n| n as f32 / side as f32 * 2.0 - 1.0);
            mesh.vertices.push(Vertex {
                position: [at[0], high(at[0], at[1]), at[1]],
                normal: [0.0, 1.0, 0.0],
                uv: [(at[0] + 1.0) / 8.0 + shift, at[1]],
                color: [255; 4],
            });
        }
    }
    for z in 0..side {
        for x in (0..wide - 1).filter(|x| *x != half) {
            let a = z * wide + x;
            let (b, c, d) = (a + 1, a + wide, a + wide + 1);
            mesh.triangles.extend([[a, c, b], [b, c, d]]);
        }
    }
    mesh
}

fn area(mesh: &Mesh, triangles: &[[u32; 3]]) -> f32 {
    let flat = |v: u32| mesh.vertices[v as usize].position;
    let one = |t: &[u32; 3]| {
        let [a, b, c] = t.map(flat);
        // Seen from above, a triangle turned over counts against the rest.
        ((b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2])) / 2.0
    };
    triangles.iter().map(one).sum()
}

#[test]
fn a_flat_sheet_is_made_of_few_triangles_that_cover_the_same() {
    let mut mesh = sheet(24, |_, _| 0.0);
    let own = mesh.clone();
    let made = make_lesser(&mut mesh);
    assert!(made.len() >= 2, "{}", made.len());
    let mut last = mesh.triangles.len();
    for (level, strays) in mesh.lesser.iter().zip(&made).take(1) {
        assert!(level.len() * 4 <= last * 3);
        last = level.len();
        assert!(*strays < 1e-3, "{strays}");
        // Along the parting, not over it, so no vertex is added.
        assert!(level
            .iter()
            .flatten()
            .all(|v| (*v as usize) < own.vertices.len()));
        assert!((area(&mesh, level) - 4.0).abs() < 1e-3);
        // No triangle reaches over the middle, where the image parts.
        for triangle in level {
            let part = triangle.map(|v| mesh.vertices[v as usize].uv[0] >= 0.5);
            assert!(part.iter().all(|p| *p == part[0]));
        }
    }
}

/// Gives a sheet a back: each triangle once more, the other way round, its corners at the
/// same places. With `crossed`, each square of the back is parted along its other diagonal.
fn backed(front: &Mesh, crossed: bool) -> Mesh {
    let mut mesh = front.clone();
    let first = front.vertices.len() as u32;
    mesh.vertices
        .extend(front.vertices.iter().map(|vertex| Vertex {
            normal: vertex.normal.map(|n| -n),
            ..*vertex
        }));
    for two in front.triangles.chunks(2) {
        let [a, c, b, d] = [two[0][0], two[0][1], two[0][2], two[1][2]].map(|v| v + first);
        mesh.triangles.extend(if crossed {
            [[a, b, d], [a, d, c]]
        } else {
            [[a, b, c], [b, d, c]]
        });
    }
    mesh
}

#[test]
fn a_leaf_with_a_back_of_its_own_does_not_shrink() {
    // Every edge of the leaf is one of two triangles, a front and a back.
    for crossed in [false, true] {
        let mut mesh = backed(&sheet(24, |_, _| 0.0), crossed);
        let made = make_lesser(&mut mesh);
        assert!(!made.is_empty() && made[0] < 1e-3, "{made:?}");
        let up = |triangle: &[u32; 3]| area(&mesh, &[*triangle]) > 0.0;
        let (front, back): (Vec<_>, Vec<_>) = mesh.lesser[0].iter().partition(|t| up(t));
        let covers = [front, back].map(|side| area(&mesh, &side));
        assert!((covers[0] - 4.0).abs() < 1e-3, "{covers:?}");
        assert!((covers[1] + 4.0).abs() < 1e-3, "{covers:?}");
    }
}

#[test]
fn a_lesser_level_strays_no_further_than_it_says() {
    let hill = |x: f32, z: f32| 0.3 * (3.0 * x).sin() * (2.0 * z).cos();
    let mut mesh = sheet(32, hill);
    let made = make_lesser(&mut mesh);
    assert!(made.len() >= 2);
    assert!(made.is_sorted_by(|a, b| a <= b));
    for (level, strays) in mesh.lesser.iter().zip(&made) {
        // The middle of each triangle against the hill there.
        let worst = level.iter().map(|triangle| {
            let [a, b, c] = triangle.map(|v| mesh.vertices[v as usize].position);
            let at = [0, 1, 2].map(|i| (a[i] + b[i] + c[i]) / 3.0);
            (at[1] - hill(at[0], at[2])).abs()
        });
        let worst = worst.fold(0.0, f32::max);
        assert!(worst < 4.0 * strays + 0.01, "{worst} {}", strays);
        assert!((area(&mesh, level) - 4.0).abs() < 0.1);
    }
}

#[test]
fn a_mesh_whose_images_are_all_in_pieces_has_them_carried_on() {
    // Each square has its own corners and its own part of the image, turned about.
    let whole = sheet(24, |_, _| 0.0);
    let mut mesh = Mesh::default();
    for (number, two) in whole.triangles.chunks(2).enumerate() {
        let first = mesh.vertices.len() as u32;
        let corners = [two[0][0], two[0][2], two[0][1], two[1][2]];
        mesh.vertices.extend(corners.map(|v| {
            let mut vertex = whole.vertices[v as usize];
            let [x, _, z] = vertex.position;
            let part = number as f32;
            vertex.uv = if number % 2 == 0 {
                [x + part, z]
            } else {
                [z + part, x]
            };
            vertex
        }));
        let square = [[0, 2, 1], [1, 2, 3]];
        mesh.triangles.extend(square.map(|t| t.map(|v| v + first)));
    }
    mesh.weights = vec![[(0, 1.0); 4]; mesh.vertices.len()];
    let own = mesh.clone();
    let made = make_lesser(&mut mesh);
    assert!(!made.is_empty() && made[0] > 0.01, "{made:?}");
    assert_eq!(mesh.vertices[..own.vertices.len()], own.vertices);
    assert_eq!(mesh.weights.len(), mesh.vertices.len());
    assert!(mesh.vertices.len() > own.vertices.len());
    for level in &mesh.lesser {
        assert!((area(&mesh, level) - 4.0).abs() < 0.2);
        for triangle in level {
            // The image of the piece it is of, wherever its corners have gone.
            let corners = triangle.map(|v| mesh.vertices[v as usize]);
            let part = |v: &Vertex| [v.uv[0] - v.position[0], v.uv[0] - v.position[2]];
            let [a, b, c] = [&corners[0], &corners[1], &corners[2]].map(part);
            let same = |i: usize| (a[i] - b[i]).abs() < 1e-3 && (a[i] - c[i]).abs() < 1e-3;
            assert!(same(0) || same(1), "{corners:?}");
        }
    }
}

#[test]
fn a_small_mesh_or_a_broken_one_is_left_as_it_is() {
    assert!(make_lesser(&mut sheet(4, |_, _| 0.0)).is_empty());
    assert!(make_lesser(&mut Mesh::default()).is_empty());
    assert!(make_lesser(&mut sheet(24, |x, _| if x > 0.9 { f32::NAN } else { 0.0 })).is_empty());
    // Every corner at one place: there is nothing to make less of.
    let mut point = sheet(24, |_, _| 0.0);
    point
        .vertices
        .iter_mut()
        .for_each(|v| v.position = [1.0; 3]);
    assert!(make_lesser(&mut point).is_empty());
}

#[test]
fn the_edges_of_a_part_of_a_body_stay_where_they_meet_the_next() {
    let mut mesh = sheet(24, |_, _| 0.0);
    mesh.bones = vec![Bone {
        name: "Arm".to_owned(),
        parent: None,
        rest: Frame::IDENTITY,
    }];
    mesh.weights = vec![[(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]; mesh.vertices.len()];
    let rim = |mesh: &Mesh, triangles: &[[u32; 3]]| {
        let at = |v: &u32| mesh.vertices[*v as usize].position;
        let on_rim = |p: &[f32; 3]| p[0].abs() == 1.0 || p[2].abs() == 1.0;
        let points = triangles.iter().flatten().map(at).filter(on_rim);
        let points = points.map(|p| p.map(f32::to_bits));
        points.collect::<std::collections::BTreeSet<_>>()
    };
    let full = rim(&mesh, &mesh.triangles);
    assert!(!make_lesser(&mut mesh).is_empty());
    for level in &mesh.lesser {
        assert_eq!(rim(&mesh, level), full);
    }
}
