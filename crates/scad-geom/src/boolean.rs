//! 3D boolean operations, computed by the Manifold library.

use crate::exact::Surfaces;
use crate::mesh::{Color, Mesh};
use crate::shape::{BooleanOp, Point2};
use manifold3d::{Manifold, MeshGL64, MeshGL64Options, OpType, reserve_ids};
use rustc_hash::FxHashMap;

/// Remembers which colour and exact surface each triangle had before the operation.
#[derive(Default)]
struct Palette {
    colors: FxHashMap<u32, Color>,
    surfaces: Surfaces,
}

impl Palette {
    /// `None` when the mesh does not enclose a volume.
    fn import(&mut self, mesh: &Mesh, repaint: impl Fn(Color) -> Color) -> Option<Manifold> {
        let mut order: Vec<usize> = (0..mesh.triangles.len()).collect();
        order.sort_by_key(|&i| mesh.colors[i]);
        let mut runs = Vec::new();
        let mut colors = Vec::new();
        for (position, &index) in order.iter().enumerate() {
            if colors.last() != Some(&mesh.colors[index]) {
                colors.push(mesh.colors[index]);
                runs.push(position as u64 * 3);
            }
        }
        runs.push(order.len() as u64 * 3);
        let first = reserve_ids(colors.len() as u32);
        let ids: Vec<u32> = (first..).take(colors.len()).collect();
        self.colors.extend(ids.iter().copied().zip(colors.into_iter().map(repaint)));

        let vertices: Vec<f64> = mesh.vertices.iter().flatten().copied().collect();
        let triangles: Vec<u64> = order.iter().flat_map(|&i| mesh.triangles[i].map(u64::from)).collect();
        let mut faces: Vec<u64> = Vec::new();
        if let Some(Surfaces { table, of }) = &mesh.surfaces {
            let first = self.surfaces.table.len() as u64;
            self.surfaces.table.extend_from_slice(table);
            faces.extend(order.iter().map(|&i| first + u64::from(of[i])));
        }
        let mut options = MeshGL64Options::new().runs(&runs, &ids);
        if !faces.is_empty() {
            options = options.face_id(&faces);
        }
        let input = MeshGL64::new_with_options(&vertices, 3, &triangles, options).ok()?;
        let solid = Manifold::from_meshgl64(&input).ok()?;
        solid.status().ok()?;
        Some(solid)
    }

    fn export(self, solid: &Manifold) -> Mesh {
        let mut mesh = self.export_all(solid);
        mesh.surfaces = mesh.surfaces.map(Surfaces::without_unused);
        mesh
    }

    /// The table of surfaces stays as it is, with those of all operands in their order.
    fn export_all(self, solid: &Manifold) -> Mesh {
        let output = solid.to_meshgl64();
        let stride = output.num_prop().max(3);
        let vertices: Vec<_> = output.vert_properties().chunks_exact(stride).map(|v| [v[0], v[1], v[2]]).collect();
        let mut target: Vec<u32> = (0..vertices.len() as u32).collect();
        for (from, to) in output.merge_from_vert().into_iter().zip(output.merge_to_vert()) {
            target[from as usize] = to as u32;
        }
        let corners = output.tri_verts();
        let triangles: Vec<_> =
            corners.as_chunks::<3>().0.iter().map(|t| [t[0], t[1], t[2]].map(|i| target[i as usize])).collect();
        let mut colors = vec![Color::NONE; triangles.len()];
        let runs = output.run_index();
        for (range, id) in runs.windows(2).zip(output.run_original_id()) {
            let color = self.colors.get(&id).copied().unwrap_or_default();
            colors[range[0] as usize / 3..range[1] as usize / 3].fill(color);
        }
        let Surfaces { table, .. } = self.surfaces;
        let of = || output.face_id().iter().map(|&face| face as u32).collect();
        let surfaces = (!table.is_empty()).then(|| Surfaces { table, of: of() });
        Mesh { vertices, triangles, colors, surfaces }
    }
}

/// An operand that is not a closed solid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NotClosed {
    pub operand: usize,
}

/// Combines solids. For a difference, everything after the first operand is removed from it.
pub(crate) fn boolean(op: BooleanOp, operands: &[&Mesh]) -> Result<Mesh, NotClosed> {
    match operands {
        [] => return Ok(Mesh::default()),
        [only] => return Ok((*only).clone()),
        _ => {}
    }
    if op == BooleanOp::Union && disjoint(operands) {
        let mut result = operands[0].clone();
        operands[1..].iter().for_each(|mesh| result.append(mesh));
        return Ok(result);
    }
    let (palette, solid) = combined(op, operands)?;
    Ok(palette.export(&solid))
}

/// The same for operands with surfaces, whose tables are joined and keep the surfaces that are gone.
pub(crate) fn boolean_with_all_surfaces(op: BooleanOp, operands: &[&Mesh]) -> Result<Mesh, NotClosed> {
    let (palette, solid) = combined(op, operands)?;
    Ok(palette.export_all(&solid))
}

fn combined(op: BooleanOp, operands: &[&Mesh]) -> Result<(Palette, Manifold), NotClosed> {
    // Surfaces left behind by an uncoloured cutter take the colour of the body, if it has only one.
    let colors = &operands[0].colors;
    let body = colors.first().filter(|first| colors.iter().all(|c| c == *first)).copied().unwrap_or_default();
    let mut palette = Palette::default();
    let mut solids = Vec::with_capacity(operands.len());
    for (operand, mesh) in operands.iter().enumerate() {
        let is_cutter = op == BooleanOp::Difference && operand > 0;
        let repaint = |color| if is_cutter && color == Color::NONE { body } else { color };
        solids.push(palette.import(mesh, repaint).ok_or(NotClosed { operand })?);
    }
    let op = match op {
        BooleanOp::Union => OpType::Add,
        BooleanOp::Difference => OpType::Subtract,
        BooleanOp::Intersection => OpType::Intersect,
    };
    Ok((palette, Manifold::batch_boolean(&solids, op)))
}

/// The same solid without edges and corners that several parts of it share. `None` when the mesh is
/// not closed. Details smaller than the tolerance disappear.
pub(crate) fn separated(mesh: &Mesh, tolerance: f64) -> Option<Mesh> {
    let mut palette = Palette::default();
    let solid = palette.import(mesh, |color| color)?;
    Some(palette.export(&solid.simplify(tolerance)))
}

/// True when no two bounding boxes touch, so that a union is just both meshes side by side.
fn disjoint(meshes: &[&Mesh]) -> bool {
    let mut bounds: Vec<_> = meshes.iter().filter_map(|mesh| mesh.bounds()).collect();
    bounds.sort_by(|a, b| a.min[0].total_cmp(&b.min[0]));
    bounds.iter().enumerate().all(|(i, a)| {
        let candidates = bounds[i + 1..].iter().take_while(|b| b.min[0] <= a.max[0]);
        candidates.into_iter().all(|b| !a.overlaps(b))
    })
}

/// The sum of any two solids. It pairs all triangles of both, which is slow.
pub(crate) fn sum_of_pairs(a: &Mesh, b: &Mesh) -> Result<Mesh, NotClosed> {
    let mut palette = Palette::default();
    let mut import = |operand, mesh| palette.import(mesh, |_| Color::NONE).ok_or(NotClosed { operand });
    let sum = import(0, a)?.minkowski_sum(&import(1, b)?);
    Ok(palette.export(&sum))
}

/// Outlines of the shadow on the XY plane, or of the section through it.
pub(crate) fn project(mesh: &Mesh, cut: bool) -> Result<Vec<Vec<Point2>>, NotClosed> {
    let solid = Palette::default().import(mesh, |color| color).ok_or(NotClosed { operand: 0 })?;
    Ok(if cut { solid.slice_at_z(0.0) } else { solid.project() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::cuboid;
    use scad_eval::IDENTITY;

    fn cube(size: f64, at: f64, color: Color) -> Mesh {
        let mut mesh = cuboid([size; 3], false);
        let mut matrix = IDENTITY;
        (0..3).for_each(|axis| matrix[axis][3] = at);
        mesh.transform(&matrix);
        mesh.paint(color);
        mesh
    }

    #[test]
    fn volumes_and_colors() {
        let red = Color::from_components([1.0, 0.0, 0.0, 1.0]);
        let (a, b) = (cube(10.0, 0.0, red), cube(10.0, 5.0, Color::NONE));
        for (op, volume) in
            [(BooleanOp::Union, 1875.0), (BooleanOp::Difference, 875.0), (BooleanOp::Intersection, 125.0)]
        {
            let result = boolean(op, &[&a, &b]).unwrap();
            assert!(result.is_closed());
            assert!((result.volume() - volume).abs() < 1e-9);
        }
        let cut = boolean(BooleanOp::Difference, &[&a, &b]).unwrap();
        assert!(cut.colors.iter().all(|color| *color == red));
        let blue = Color::from_components([0.0, 0.0, 1.0, 1.0]);
        let cut = boolean(BooleanOp::Difference, &[&a, &cube(10.0, 5.0, blue)]).unwrap();
        assert_eq!(cut.colors.iter().filter(|color| **color == blue).count(), 6);
    }

    #[test]
    fn open_operand_is_reported() {
        let mut open = cube(10.0, 0.0, Color::NONE);
        open.triangles.pop();
        open.colors.pop();
        let other = cube(10.0, 5.0, Color::NONE);
        assert_eq!(boolean(BooleanOp::Union, &[&other, &open]), Err(NotClosed { operand: 1 }));
    }
}
