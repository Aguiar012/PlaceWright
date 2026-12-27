//! Lesser levels of detail made for a mesh whose file has none: fewer triangles, each
//! level with how far its surface strays from the full one.
//!
//! Vertices are drawn in to a neighbour one after another, those that change the surface
//! least first, by the quadrics of Garland and Heckbert's "Surface Simplification Using
//! Quadric Error Metrics". A vertex on an edge of the surface moves only along the edge, and
//! not at all in a mesh with bones, which may meet another there.
//! One where the images or the normals part moves along the parting for no more than that;
//! moved across it, the images of one side are carried on past their end, so the way it
//! went counts as straying too. A mesh whose images are in many small pieces would
//! otherwise have no lesser level.
//!
//! The front and the back of a leaf, two triangles at one place, are one surface that ends
//! where they do.

use std::collections::HashMap;

use crate::{Mesh, Vertex};

/// The most lesser levels made of one mesh, each with about a quarter of the triangles of
/// the one before: the meshes of each level are drawn apart, so more would cost more calls
/// to the device than they save it.
pub const MOST_LESSER: usize = 3;

/// A mesh with fewer triangles than this is given none: drawing it whole costs little more.
const FEWEST: usize = 100;

/// How far a level may stray, as a share of the longest side of the box round the mesh.
const FURTHEST: f64 = 0.1;

/// How much an edge of the surface counts for beside the triangles.
const EDGE_WEIGHT: f64 = 10.0;

/// The most rounds of drawing in. Each takes a good share of what can go.
const ROUNDS: usize = 60;

/// How high a triangle has to be for how long it is: one left lower is all but a line, and
/// says nothing of how its images run.
const THIN: f64 = 0.01;

/// The cosine of the widest angle at which two triangles that meet are a surface folded back
/// on itself, whose fold is an edge.
const FOLDED: f64 = 0.95;

/// How much of the way a vertex goes across a parting counts as straying.
const ACROSS: f64 = 0.5;

type Point = [f64; 3];

fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The sum of the squares of how far a point is from some planes, each by its weight.
#[derive(Clone, Copy, Default)]
struct Quadric {
    /// Of the squares and products of the normals: xx, yy, zz, xy, xz and yz.
    square: [f64; 6],
    line: Point,
    rest: f64,
    weight: f64,
}

impl Quadric {
    fn plane(normal: Point, through: Point, weight: f64) -> Quadric {
        let [x, y, z] = normal;
        let off = -dot(normal, through);
        Quadric {
            square: [x * x, y * y, z * z, x * y, x * z, y * z].map(|n| n * weight),
            line: normal.map(|n| n * off * weight),
            rest: off * off * weight,
            weight,
        }
    }

    fn add(&mut self, other: &Quadric) {
        for (mine, theirs) in self.square.iter_mut().zip(other.square) {
            *mine += theirs;
        }
        for (mine, theirs) in self.line.iter_mut().zip(other.line) {
            *mine += theirs;
        }
        self.rest += other.rest;
        self.weight += other.weight;
    }

    fn sum(&self, [x, y, z]: Point) -> f64 {
        let [xx, yy, zz, xy, xz, yz] = self.square;
        let squares = xx * x * x + yy * y * y + zz * z * z;
        let products = xy * x * y + xz * x * z + yz * y * z;
        squares + 2.0 * (products + dot(self.line, [x, y, z])) + self.rest
    }
}

/// How far, squared, a point of both quadrics' planes is from them, were it moved to `at`.
fn strayed(a: &Quadric, b: &Quadric, at: Point) -> f64 {
    let weight = a.weight + b.weight;
    if weight > 0.0 {
        ((a.sum(at) + b.sum(at)) / weight).max(0.0)
    } else {
        0.0
    }
}

/// A mesh being made less. Vertices at one place are one point.
struct Work {
    /// The mesh's own, then those made for what is moved across a parting.
    vertices: Vec<Vertex>,
    /// Which of the mesh's own each made one stands for.
    of: Vec<u32>,
    at: Vec<Point>,
    /// The point of each vertex.
    point: Vec<u32>,
    /// How far the images round each point have been carried past their end.
    carried: Vec<f64>,
    triangles: Vec<[u32; 3]>,
    quadrics: Vec<Quadric>,
    /// Whether the edges of the surface stay as they are. A mesh with bones may be one part of
    /// a body, whose edges lie on those of the parts beside it.
    holds_edges: bool,
    /// The triangles round each point: where each one's begin in `round`.
    begins: Vec<u32>,
    round: Vec<u32>,
}

/// What takes the place of a vertex drawn in.
#[derive(Clone, Copy)]
enum Stand {
    Held(u32),
    Made(Vertex),
}

impl Work {
    fn new(mesh: &Mesh) -> Work {
        let mut known: HashMap<[u32; 3], u32> = HashMap::with_capacity(mesh.vertices.len());
        let mut at = Vec::new();
        let point = mesh.vertices.iter().map(|vertex| {
            // Nought is one place, whatever its sign.
            let key = vertex.position.map(|n| (n + 0.0).to_bits());
            *known.entry(key).or_insert_with(|| {
                at.push(vertex.position.map(f64::from));
                at.len() as u32 - 1
            })
        });
        let point: Vec<u32> = point.collect();
        let mut work = Work {
            vertices: mesh.vertices.clone(),
            of: Vec::new(),
            carried: vec![0.0; at.len()],
            quadrics: vec![Quadric::default(); at.len()],
            at,
            point,
            triangles: mesh.triangles.clone(),
            holds_edges: !mesh.bones.is_empty(),
            begins: Vec::new(),
            round: Vec::new(),
        };
        work.settle();
        work
    }

    fn points(&self, triangle: [u32; 3]) -> [u32; 3] {
        triangle.map(|vertex| self.point[vertex as usize])
    }

    /// Drops the triangles with no surface left and finds those round each point.
    fn settle(&mut self) {
        let mut triangles = std::mem::take(&mut self.triangles);
        triangles.retain(|triangle| {
            let [a, b, c] = self.points(*triangle);
            a != b && b != c && c != a
        });
        self.begins.clear();
        self.begins.resize(self.at.len() + 1, 0);
        for triangle in &triangles {
            for point in self.points(*triangle) {
                self.begins[point as usize + 1] += 1;
            }
        }
        for point in 1..self.begins.len() {
            self.begins[point] += self.begins[point - 1];
        }
        let mut next = self.begins.clone();
        self.round.clear();
        self.round.resize(triangles.len() * 3, 0);
        for (number, triangle) in triangles.iter().enumerate() {
            for point in self.points(*triangle) {
                let place = &mut next[point as usize];
                self.round[*place as usize] = number as u32;
                *place += 1;
            }
        }
        self.triangles = triangles;
    }

    fn around(&self, point: u32) -> impl Iterator<Item = [u32; 3]> + '_ {
        let (from, to) = (self.begins[point as usize], self.begins[point as usize + 1]);
        let round = &self.round[from as usize..to as usize];
        round.iter().map(|number| self.triangles[*number as usize])
    }

    fn normal(&self, points: [u32; 3]) -> Point {
        let [a, b, c] = points.map(|point| self.at[point as usize]);
        cross(minus(b, a), minus(c, a))
    }

    /// How many triangles have both points.
    fn shared(&self, a: u32, b: u32) -> usize {
        let holds = |triangle: &[u32; 3]| self.points(*triangle).contains(&b);
        self.around(a).filter(holds).count()
    }

    /// Whether the surface ends at the side from `a` to `b`: every triangle there lies the
    /// same way from it. One alone does, and so do the front and the back of a leaf made with
    /// both, whose corners are at the same places.
    fn ends(&self, a: u32, b: u32) -> bool {
        let start = self.at[a as usize];
        let along = minus(self.at[b as usize], start);
        let long = dot(along, along);
        // Which way each triangle lies from the side, square to it.
        let mut ways = self.around(a).filter_map(|triangle| {
            let points = self.points(triangle);
            let third = points
                .into_iter()
                .find(|point| *point != a && *point != b)?;
            points.contains(&b).then(|| {
                let way = minus(self.at[third as usize], start);
                let on = dot(way, along) / long;
                minus(way, along.map(|n| n * on))
            })
        });
        let Some(first) = ways.next() else {
            return false;
        };
        ways.all(|way| dot(first, way) > FOLDED * (dot(first, first) * dot(way, way)).sqrt())
    }

    /// Whether each point is on an edge of the surface.
    fn edges(&self) -> Vec<bool> {
        let mut on = vec![false; self.at.len()];
        for triangle in &self.triangles {
            let points = self.points(*triangle);
            for side in 0..3 {
                let (a, b) = (points[side], points[(side + 1) % 3]);
                if self.ends(a, b) {
                    on[a as usize] = true;
                    on[b as usize] = true;
                }
            }
        }
        on
    }

    /// Gives each point the planes of the triangles round it, and of the walls that stand
    /// on the edges of the surface.
    fn weigh(&mut self) {
        for number in 0..self.triangles.len() {
            let points = self.points(self.triangles[number]);
            let normal = self.normal(points);
            let twice = dot(normal, normal).sqrt();
            if twice <= 0.0 {
                continue;
            }
            let normal = normal.map(|n| n / twice);
            let own = Quadric::plane(normal, self.at[points[0] as usize], twice / 2.0);
            for point in points {
                self.quadrics[point as usize].add(&own);
            }
            for side in 0..3 {
                let (a, b) = (points[side], points[(side + 1) % 3]);
                if !self.ends(a, b) {
                    continue;
                }
                let along = minus(self.at[b as usize], self.at[a as usize]);
                let long = dot(along, along);
                let wall = cross(along, normal).map(|n| n / long.sqrt());
                let wall = Quadric::plane(wall, self.at[a as usize], long * EDGE_WEIGHT);
                self.quadrics[a as usize].add(&wall);
                self.quadrics[b as usize].add(&wall);
            }
        }
    }

    /// What stands at `to` for each vertex at `from` when that is drawn in to it: the one it
    /// shares a triangle with, or that a vertex much as it is does. Returns whether one has
    /// neither and is moved across a parting.
    fn stand_ins(&self, from: u32, to: u32, out: &mut Vec<(u32, Stand)>) -> bool {
        out.clear();
        for triangle in self.around(from) {
            let points = self.points(triangle);
            let mine = (0..3).find(|i| points[*i] == from);
            let theirs = (0..3).find(|i| points[*i] == to);
            if let (Some(mine), Some(theirs)) = (mine, theirs) {
                if out.iter().all(|(vertex, _)| *vertex != triangle[mine]) {
                    out.push((triangle[mine], Stand::Held(triangle[theirs])));
                }
            }
        }
        let (sure, mut across) = (out.len(), false);
        for triangle in self.around(from) {
            for vertex in triangle {
                if self.point[vertex as usize] != from || out.iter().any(|(v, _)| *v == vertex) {
                    continue;
                }
                let like = out[..sure].iter().find(|(v, _)| self.alike(*v, vertex));
                let stand = like.map_or_else(
                    || Stand::Made(self.carried_on(triangle, vertex, to)),
                    |(_, stand)| *stand,
                );
                across |= like.is_none();
                out.push((vertex, stand));
            }
        }
        across
    }

    /// A vertex at `to` with the images of a triangle carried on as far as that, in the
    /// place of one of its corners.
    fn carried_on(&self, triangle: [u32; 3], vertex: u32, to: u32) -> Vertex {
        let [a, b, c] = triangle.map(|v| self.at[self.point[v as usize] as usize]);
        let (right, up) = (minus(b, a), minus(c, a));
        let way = minus(self.at[to as usize], a);
        let (rr, ru, uu) = (dot(right, right), dot(right, up), dot(up, up));
        let (wr, wu) = (dot(way, right), dot(way, up));
        let whole = rr * uu - ru * ru;
        let (s, t) = ((wr * uu - wu * ru) / whole, (wu * rr - wr * ru) / whole);
        let own = self.vertices[vertex as usize];
        // A sliver says little of where its images run.
        let sound = whole > 1e-6 * rr * uu && s.abs().max(t.abs()) < 16.0;
        let uv = triangle.map(|v| self.vertices[v as usize].uv);
        let on = |i: usize| {
            let [a, b, c] = uv.map(|uv| f64::from(uv[i]));
            (a + (b - a) * s + (c - a) * t) as f32
        };
        Vertex {
            position: self.at[to as usize].map(|n| n as f32),
            uv: if sound { [on(0), on(1)] } else { own.uv },
            ..own
        }
    }

    /// Whether two vertices at one place wear the images and the light alike.
    fn alike(&self, a: u32, b: u32) -> bool {
        let [a, b] = [a, b].map(|vertex| &self.vertices[vertex as usize]);
        let turned: f32 = (0..3).map(|i| a.normal[i] * b.normal[i]).sum();
        let apart = (a.uv[0] - b.uv[0]).abs().max((a.uv[1] - b.uv[1]).abs());
        turned > 0.5 && apart < 1e-3 && a.color == b.color
    }

    /// Whether a triangle round `from` would turn over, or be left all but a line, were it
    /// drawn in to `to`.
    fn turns(&self, from: u32, to: u32) -> bool {
        self.around(from).any(|triangle| {
            let points = self.points(triangle);
            if points.contains(&to) {
                return false;
            }
            let was = self.normal(points);
            let points = points.map(|p| if p == from { to } else { p });
            let now = self.normal(points);
            let [a, b, c] = points.map(|p| self.at[p as usize]);
            let sides = [minus(b, a), minus(c, b), minus(a, c)].map(|side| dot(side, side));
            let longest = sides.into_iter().fold(0.0, f64::max);
            let thin = dot(now, now) <= THIN * THIN * longest * longest;
            thin || dot(was, now) <= 0.25 * (dot(was, was) * dot(now, now)).sqrt()
        })
    }

    /// What drawing `from` in to `to` costs: how far, squared, the surface strays, or its
    /// images if it is moved across a parting.
    fn cost(&self, from: u32, to: u32, parts: bool, pairs: &mut Vec<(u32, Stand)>) -> f64 {
        let [own, theirs] = [from, to].map(|point| &self.quadrics[point as usize]);
        let strays = strayed(own, theirs, self.at[to as usize]);
        if parts && self.stand_ins(from, to, pairs) {
            strays.max(self.carries(from, to).powi(2))
        } else {
            strays
        }
    }

    /// How far images will have been carried past their end once `from` is drawn in to `to`.
    fn carries(&self, from: u32, to: u32) -> f64 {
        let way = minus(self.at[from as usize], self.at[to as usize]);
        self.carried[from as usize] + ACROSS * dot(way, way).sqrt()
    }

    /// Whether images or normals part at each point: more than one vertex is there.
    fn partings(&self) -> Vec<bool> {
        let mut first = vec![u32::MAX; self.at.len()];
        let mut parts = vec![false; self.at.len()];
        for vertex in self.triangles.iter().flatten() {
            let point = self.point[*vertex as usize] as usize;
            if first[point] == u32::MAX {
                first[point] = *vertex;
            }
            parts[point] |= first[point] != *vertex;
        }
        parts
    }

    /// One round: draws in the points that change the surface least, no two beside each
    /// other, until `target` triangles are left. Returns how far, squared, the worst of
    /// them strayed, or nothing if none could go.
    fn round(&mut self, target: usize, most: f64) -> Option<f64> {
        let (edge, parts) = (self.edges(), self.partings());
        let mut pairs = Vec::new();
        let mut wanted: Vec<(f64, u32, u32)> = Vec::new();
        let mut near: Vec<u32> = Vec::new();
        for from in 0..self.at.len() as u32 {
            near.clear();
            near.extend(self.around(from).flat_map(|triangle| self.points(triangle)));
            near.sort_unstable();
            near.dedup();
            let mut best: Option<(f64, u32)> = None;
            for &to in near.iter().filter(|to| **to != from) {
                let may = || !self.holds_edges && self.ends(from, to);
                if edge[from as usize] && !may() {
                    continue;
                }
                let cost = self.cost(from, to, parts[from as usize], &mut pairs);
                if cost <= most && best.is_none_or(|(held, _)| cost < held) {
                    best = Some((cost, to));
                }
            }
            wanted.extend(best.map(|(cost, to)| (cost, from, to)));
        }
        wanted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        // What costs far more than what else could go waits for a later round.
        let enough = wanted.get(wanted.len() / 2).map_or(0.0, |(cost, ..)| *cost);
        let mut left = self.triangles.len();
        let mut held = vec![false; self.at.len()];
        let mut moved: Vec<u32> = (0..self.vertices.len() as u32).collect();
        let mut worst = None;
        for (cost, from, to) in wanted {
            if left <= target || cost > enough && worst.is_some() {
                break;
            }
            if held[from as usize] || held[to as usize] || self.turns(from, to) {
                continue;
            }
            if self.stand_ins(from, to, &mut pairs) {
                let carries = self.carries(from, to);
                let carried = &mut self.carried[to as usize];
                *carried = carried.max(carries);
            }
            left -= self.shared(from, to).min(left);
            for (vertex, stand) in &pairs {
                moved[*vertex as usize] = match stand {
                    Stand::Held(stands) => *stands,
                    Stand::Made(made) => {
                        let own = self.vertices.len() - self.of.len();
                        let of = (*vertex as usize).checked_sub(own);
                        self.of.push(of.map_or(*vertex, |at| self.of[at]));
                        self.vertices.push(*made);
                        self.point.push(to);
                        self.vertices.len() as u32 - 1
                    }
                };
            }
            for triangle in self.around(from) {
                for point in self.points(triangle) {
                    held[point as usize] = true;
                }
            }
            let own = self.quadrics[from as usize];
            self.quadrics[to as usize].add(&own);
            worst = Some(cost);
        }
        worst?;
        for triangle in &mut self.triangles {
            *triangle = triangle.map(|vertex| moved[vertex as usize]);
        }
        self.settle();
        worst
    }
}

/// Makes lesser levels of detail for a mesh that has none, the fullest first, and returns
/// about how far the surface of each is from the full one's, in studs of the mesh's own
/// space. A small mesh is given none, nor one whose surface cannot be made of fewer
/// triangles and stay near what it is. The vertices the mesh had stay as they are, and any
/// that only a lesser level has come after them.
pub fn make_lesser(mesh: &mut Mesh) -> Vec<f32> {
    let mut made = Vec::new();
    let sound = |vertex: &Vertex| vertex.position.iter().all(|n| n.is_finite());
    let has = !(mesh.lesser.is_empty() && mesh.face.is_empty());
    if has || mesh.triangles.len() < FEWEST || !mesh.vertices.iter().all(sound) {
        return made;
    }
    let (low, high) = mesh.bounds();
    let longest = (0..3).fold(0.0, |most: f64, i| most.max(f64::from(high[i] - low[i])));
    let most = (longest * FURTHEST).powi(2);
    let mut work = Work::new(mesh);
    work.weigh();
    let mut last = mesh.triangles.len();
    let mut strays: f64 = 0.0;
    for round in 1..=ROUNDS {
        let went = work.round(last / 4, most);
        strays = strays.max(went.unwrap_or(0.0));
        let left = work.triangles.len();
        let done = went.is_none() || left < FEWEST / 16 || round == ROUNDS;
        // At the end what there is will do, if it is worth a level.
        if left <= last / 4 || done && left <= last * 3 / 4 {
            if left == 0 {
                break;
            }
            last = left;
            mesh.lesser.push(work.triangles.clone());
            made.push(strays.sqrt() as f32);
        }
        if done || made.len() == MOST_LESSER {
            break;
        }
    }
    work.give(mesh);
    made
}

impl Work {
    /// Gives a mesh the vertices made for its lesser levels, those that are used.
    fn give(&self, mesh: &mut Mesh) {
        let own = mesh.vertices.len();
        let mut place = vec![None; self.of.len()];
        for vertex in mesh.lesser.iter_mut().flatten().flatten() {
            let Some(at) = (*vertex as usize).checked_sub(own) else {
                continue;
            };
            *vertex = *place[at].get_or_insert_with(|| {
                mesh.vertices.push(self.vertices[own + at]);
                if !mesh.weights.is_empty() {
                    mesh.weights.push(mesh.weights[self.of[at] as usize]);
                }
                mesh.vertices.len() as u32 - 1
            });
        }
    }
}
