//! A part shaped by brushes ("Sculpt", GLGizmoSculpt.cpp): what is shown
//! while a stroke is made is what the model has after it, and what is
//! painted stays.

use edge_engine::{
    Bed, Model, PaintKind, SceneObject, Transform,
    sculpted::{Guard, Hands, Ray, Settings, Shown, Tool},
};
use edge_mesh::{
    Mesh,
    boolean::check,
    primitives::cuboid,
    selector::code::{self, Node},
};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};
const GUARD: Guard = Guard {
    bed: true,
    sharp: None,
};
const DOWN: [f64; 3] = [0.0, 0.0, -1.0];

fn block() -> (Model, (u64, u64)) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0, 20.0, 10.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let read = Model::open(&path).unwrap();
    let mut model = Model::new();
    model.add_plate(Some(&BED)).unwrap();
    model.import(Some(&BED), &read, None).unwrap();
    let object = &model.objects()[0];
    let which = (object.copies()[0].id(), object.shape().part_ids()[0]);
    (model, which)
}

/// Down onto the middle of the block, `on` from it.
fn over(model: &Model, on: [f64; 2]) -> Ray {
    let own = model.objects()[0].copies()[0].transform();
    let part = &model.objects()[0].shape().parts()[0];
    let ([lx, ly, _], [hx, hy, _]) = part.mesh.bounds().unwrap();
    let middle = [(lx + hx) / 2.0, (ly + hy) / 2.0, 0.0].map(f64::from);
    let at = part.transform.then(&own).apply(middle);
    Ray {
        from: [at[0] + on[0], at[1] + on[1], 100.0],
        way: DOWN,
    }
}

fn how(tool: Tool) -> Settings {
    Settings {
        tool,
        radius: 5.0,
        strength: 0.5,
        soft: true,
        keep: false,
        clay: 0.12,
    }
}

fn looks(model: &Model) -> SceneObject {
    model.objects()[0].shape().mesh("block")
}

fn corners(of: &SceneObject, t: usize) -> [[f32; 3]; 3] {
    of.triangles[t].map(|c| of.vertices[c as usize])
}

/// The triangles that are shown, put over those of the object's mesh.
fn patched(of: &SceneObject, shown: &[Shown]) -> Vec<[[f32; 3]; 3]> {
    let mut all: Vec<_> = (0..of.triangles.len()).map(|t| corners(of, t)).collect();
    for one in shown {
        all[one.triangle as usize] = one.corners;
    }
    all
}

fn alike(a: &[[[f32; 3]; 3]], b: &SceneObject, by: f32) {
    assert_eq!(a.len(), b.triangles.len());
    for (t, a) in a.iter().enumerate() {
        for (a, b) in a.iter().flatten().zip(corners(b, t).iter().flatten()) {
            assert!((a - b).abs() < by, "{a} is not {b} in triangle {t}");
        }
    }
}

/// How much of the part is painted with each of two states, in mm².
fn painted(model: &Model, kind: PaintKind) -> [f64; 2] {
    let part = &model.objects()[0].shape().parts()[0];
    let mut out = [0.0; 2];
    for (t, text) in part.paint_codes(kind) {
        for (piece, state) in code::pieces(&text, part.mesh.triangle(t as usize)).unwrap() {
            let [a, b, c] = piece.map(|c| c.map(f64::from));
            let side = |p: [f64; 3]| -> [f64; 3] { std::array::from_fn(|k| p[k] - a[k]) };
            let ([ux, uy, uz], [vx, vy, vz]) = (side(b), side(c));
            let area = (uy * vz - uz * vy)
                .hypot(uz * vx - ux * vz)
                .hypot(ux * vy - uy * vx)
                / 2.0;
            if (1..=2).contains(&state) {
                out[usize::from(state) - 1] += area;
            }
        }
    }
    out
}

/// Every triangle painted, three ways: all over, cut in four, and cut on
/// one side and on two.
fn paint(model: &mut Model, which: (u64, u64), kind: PaintKind) {
    let object = model.objects()[0].id();
    let split = |sides, special| Node::Split { sides, special };
    let [bare, one, two] = [0, 1, 2].map(Node::Leaf);
    let trees = [
        vec![two],
        vec![
            split(3, 0),
            one,
            split(3, 0),
            one,
            bare,
            two,
            bare,
            two,
            bare,
        ],
        vec![split(1, 1), split(2, 2), one, two, bare, two],
        Vec::new(),
    ];
    let count = model.objects()[0].shape().parts()[0].mesh.triangles.len();
    let codes = (0..count)
        .filter(|t| t % 4 != 3)
        .map(|t| (t as u32, code::write(&trees[t % 4])))
        .collect();
    model
        .set_paint(Some(&BED), object, kind, &[(which.1, codes)])
        .unwrap();
}

#[test]
fn a_subdivided_part_is_painted_as_it_was() {
    for kind in PaintKind::ALL {
        let (mut model, which) = block();
        paint(&mut model, which, kind);
        let was = painted(&model, kind);
        for _ in 0..3 {
            assert!(model.sculpt_subdivide(Some(&BED), which).unwrap());
            let is = painted(&model, kind);
            for (was, is) in was.iter().zip(is) {
                assert!((was - is).abs() < 0.03 * was, "{was} {is}");
            }
        }
        let part = &model.objects()[0].shape().parts()[0];
        assert_eq!(part.mesh.triangles.len(), 12 * 64);
        assert!(check::is_closed(&part.mesh));
    }
}

/// What a stroke shows is the object's mesh as it is once the stroke is in
/// the model: painted or not, and mirrored, turned and scaled unevenly.
#[test]
fn what_is_shown_is_what_comes_of_it() {
    let turned = Transform {
        rows: [
            [0.0, 1.5, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.7],
            [0.0, 0.0, 0.0],
        ],
    };
    assert!(turned.is_mirrored());
    for (colours, stands) in [(false, None), (true, None), (true, Some(turned))] {
        let (mut model, which) = block();
        if let Some(stands) = stands {
            let own = model.objects()[0].copies()[0].transform();
            model
                .set_transforms(Some(&BED), &[(which.0, stands.then(&own))])
                .unwrap();
        }
        for _ in 0..3 {
            model.sculpt_subdivide(Some(&BED), which).unwrap();
        }
        if colours {
            paint(&mut model, which, PaintKind::Color);
        }
        let hands = Hands::default();
        let (was, codes) = (looks(&model), painted(&model, PaintKind::Color));
        let state = model
            .sculpt_state(Some(&BED), &hands, which, GUARD, None)
            .unwrap();
        assert!(state.on_bed && !state.masked && state.triangles == 768);
        let sight = (over(&model, [1.0, 1.0]), DOWN);
        let mut shown = model
            .sculpt_press(
                Some(&BED),
                &hands,
                which,
                GUARD,
                how(Tool::Inflate),
                sight,
                false,
            )
            .unwrap()
            .unwrap();
        assert!(shown.len() > 10 && shown.iter().all(|one| !one.held));
        for k in 1..8 {
            let on = 1.0 + 0.5 * f64::from(k);
            shown.extend(hands.draw(&[over(&model, [on, on])], false));
        }
        for one in &shown {
            assert_eq!(one.mark, was.marks[one.triangle as usize]);
        }
        let expected = patched(&was, &shown);
        // Until then the model is what it was.
        alike(&patched(&looks(&model), &[]), &was, 1e-9);
        let kept = model.sculpt_keep(Some(&BED), &hands).unwrap();
        assert_eq!(kept, Some(which.1));
        let is = looks(&model);
        assert_eq!(is.marks, was.marks);
        alike(&expected, &is, 2e-4);
        let part = &model.objects()[0].shape().parts()[0];
        assert!(check::is_closed(&part.mesh));
        let (_, high) = part.mesh.bounds().unwrap();
        assert!(high[2] > 10.5, "{high:?}");
        assert_eq!(codes[0] > 0.0, colours);
        assert!(painted(&model, PaintKind::Color)[0] >= codes[0]);
        // Nothing more to keep.
        assert_eq!(model.sculpt_keep(Some(&BED), &hands).unwrap(), None);
    }
}

#[test]
fn a_stroke_taken_back_shows_what_was() {
    let (mut model, which) = block();
    for _ in 0..3 {
        model.sculpt_subdivide(Some(&BED), which).unwrap();
    }
    let (hands, was) = (Hands::default(), looks(&model));
    let sight = (over(&model, [0.0, 0.0]), DOWN);
    let press = |hands: &Hands, how| {
        model
            .sculpt_press(Some(&BED), hands, which, GUARD, how, sight, false)
            .unwrap()
    };
    let mut shown = press(&hands, how(Tool::Crease)).unwrap();
    shown.extend(hands.draw(&[over(&model, [3.0, 0.0])], true));
    assert!(hands.at().is_some());
    shown.extend(hands.take_back());
    alike(&patched(&was, &shown), &was, 1e-9);
    assert!(hands.at().is_none() && hands.draw(&[sight.0], false).is_empty());
    // Beside the part there is nothing to press on.
    let aside = (over(&model, [50.0, 0.0]), DOWN);
    let missed = model.sculpt_press(
        Some(&BED),
        &hands,
        which,
        GUARD,
        how(Tool::Grab),
        aside,
        false,
    );
    assert_eq!(missed.unwrap(), None);
}

/// A mask holds through strokes, and as long as the triangles are the same
/// ones.
#[test]
fn a_mask_stays_with_its_part() {
    let (mut model, which) = block();
    for _ in 0..4 {
        model.sculpt_subdivide(Some(&BED), which).unwrap();
    }
    let hands = Hands::default();
    let dab = |model: &mut Model, tool, on: [f64; 2]| {
        let sight = (over(model, on), DOWN);
        let how = Settings {
            strength: 1.0,
            ..how(tool)
        };
        let pressed = model.sculpt_press(Some(&BED), &hands, which, GUARD, how, sight, false);
        for _ in 0..4 {
            hands.draw(&[sight.0], false);
        }
        (pressed.unwrap().unwrap()).len()
            + usize::from(model.sculpt_keep(Some(&BED), &hands).unwrap().is_some())
    };
    let masked = |model: &Model| {
        let state = model.sculpt_state(Some(&BED), &hands, which, GUARD, None);
        state.unwrap().masked
    };
    let was = model.clone();
    dab(&mut model, Tool::Mask, [0.0, 0.0]);
    assert!(masked(&model));
    let held = |model: &Model| {
        let all = model.sculpt_held(Some(&BED), &hands, which, GUARD).unwrap();
        assert!(all.iter().all(|one| one.held));
        // The side on the bed is, besides.
        all.iter().filter(|one| one.corners[0][2] > 9.0).count()
    };
    let holds = held(&model);
    assert!(holds > 10);
    dab(&mut model, Tool::Inflate, [6.0, 0.0]);
    // Undone.
    assert!(masked(&was) && held(&was) == holds);
    model
        .sculpt_clear(Some(&BED), &hands, which, GUARD)
        .unwrap();
    assert!(!masked(&model) && held(&model) == 0);
    dab(&mut model, Tool::Mask, [0.0, 0.0]);
    model.sculpt_subdivide(Some(&BED), which).unwrap();
    assert!(!masked(&model));
}

/// The part changed under a stroke: the stroke is let go, not put over it.
#[test]
fn a_stroke_on_another_mesh_is_refused() {
    let (mut model, which) = block();
    let hands = Hands::default();
    let sight = (over(&model, [0.0, 0.0]), DOWN);
    let how = Settings {
        radius: 15.0,
        ..how(Tool::Inflate)
    };
    let pressed = model.sculpt_press(Some(&BED), &hands, which, GUARD, how, sight, false);
    assert!(!pressed.unwrap().unwrap().is_empty());
    model.sculpt_subdivide(Some(&BED), which).unwrap();
    let was = looks(&model);
    assert!(model.sculpt_keep(Some(&BED), &hands).is_err());
    alike(&patched(&looks(&model), &[]), &was, 1e-9);
    let missing = model.sculpt_state(Some(&BED), &hands, (which.0 + 9, which.1), GUARD, None);
    assert!(missing.is_err());
}
