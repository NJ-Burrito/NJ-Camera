//! MediaPipe's canonical face mesh (Apache-2.0): the triangle list and the texture layout.
//! Vertex `i` is landmark `i`.

use std::sync::LazyLock;

pub const VERTICES: usize = 468;

pub struct Mesh {
    /// Texture coordinate of each landmark, origin top-left.
    pub uvs: Vec<[f32; 2]>,
    /// Canonical positions in centimetres: x right in the picture, y up, z towards the camera.
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u16; 3]>,
}

pub static CANONICAL: LazyLock<Mesh> =
    LazyLock::new(|| parse(include_str!("../models/canonical_face_model.obj")));

fn parse(obj: &str) -> Mesh {
    let mut positions = Vec::new();
    let mut texture = Vec::new();
    let mut uvs = vec![[0.0; 2]; VERTICES];
    let mut triangles = Vec::new();
    for line in obj.lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("v") => {
                let v: Vec<f32> = words.filter_map(|w| w.parse().ok()).collect();
                positions.push([v[0], v[1], v[2]]);
            }
            Some("vt") => {
                let v: Vec<f32> = words.filter_map(|w| w.parse().ok()).collect();
                texture.push([v[0], 1.0 - v[1]]);
            }
            Some("f") => {
                let mut triangle = [0u16; 3];
                for (slot, corner) in triangle.iter_mut().zip(words) {
                    let mut ids = corner.split('/').filter_map(|i| i.parse::<usize>().ok());
                    let vertex = ids.next().expect("vertex index") - 1;
                    let uv = ids.next().expect("texture index") - 1;
                    uvs[vertex] = texture[uv];
                    *slot = vertex as u16;
                }
                triangles.push(triangle);
            }
            _ => {}
        }
    }
    Mesh {
        uvs,
        positions,
        triangles,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_mesh_is_complete() {
        let mesh = &*super::CANONICAL;
        assert_eq!((mesh.positions.len(), mesh.triangles.len()), (468, 898));
        // The nose tip is the front-most of these, the chin the lowest.
        assert!(mesh.positions[1][2] > mesh.positions[234][2]);
        assert!(mesh.positions[152][1] < mesh.positions[10][1]);
    }
}
