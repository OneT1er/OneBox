//! The same absolute path data, rounded caps and uniform stretching as
//! IconCatalog in the WPF client. Parse once for each Direct2D factory.
use std::collections::HashMap;
use windows::{
    Win32::Graphics::Direct2D::{Common::*, *},
    core::Result,
};
use windows_numerics::{Matrix3x2, Vector2};

struct Shape {
    path: ID2D1PathGeometry,
    bounds: D2D_RECT_F,
}
pub struct Symbols {
    stroke: ID2D1StrokeStyle,
    paths: HashMap<&'static str, Shape>,
}
fn parse(factory: &ID2D1Factory, source: &str) -> Result<Shape> {
    let mut tokens = source.split_ascii_whitespace().flat_map(|s| {
        let offset = if s.as_bytes()[0].is_ascii_alphabetic() {
            1
        } else {
            0
        };
        [s.split_at(offset).0, s.split_at(offset).1]
            .into_iter()
            .flat_map(|s| s.split(','))
            .filter(|s| !s.is_empty())
    });
    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        let mut open = false;
        while let Some(op) = tokens.next() {
            let mut num = || tokens.next().unwrap().parse::<f32>().unwrap();
            let mut point = || Vector2 { X: num(), Y: num() };
            match op {
                "M" => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN)
                    }
                    sink.BeginFigure(point(), D2D1_FIGURE_BEGIN_FILLED);
                    open = true;
                }
                "L" => sink.AddLine(point()),
                "Z" => {
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    open = false;
                }
                "A" => sink.AddArc(&D2D1_ARC_SEGMENT {
                    size: D2D_SIZE_F {
                        width: num(),
                        height: num(),
                    },
                    rotationAngle: num(),
                    arcSize: if num() == 1. {
                        D2D1_ARC_SIZE_LARGE
                    } else {
                        D2D1_ARC_SIZE_SMALL
                    },
                    sweepDirection: if num() == 1. {
                        D2D1_SWEEP_DIRECTION_CLOCKWISE
                    } else {
                        D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
                    },
                    point: Vector2 { X: num(), Y: num() },
                }),
                "C" => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: point(),
                    point2: point(),
                    point3: point(),
                }),
                _ => unreachable!("unsupported bundled path command"),
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN)
        }
        sink.Close()?;
        let bounds = path.GetBounds(None)?;
        Ok(Shape { path, bounds })
    }
}
impl Symbols {
    pub fn new(factory: &ID2D1Factory) -> Result<Self> {
        let stroke = unsafe {
            factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.,
                    ..Default::default()
                },
                None,
            )?
        };
        let mut paths = HashMap::new();
        for line in include_str!("../assets/icons.txt").lines() {
            let (name, source) = line.split_once(' ').unwrap();
            paths.insert(name, parse(factory, source)?);
        }
        Ok(Self { paths, stroke })
    }
    pub fn draw(
        &self,
        target: &ID2D1DCRenderTarget,
        brush: &ID2D1SolidColorBrush,
        name: &str,
        rect: D2D_RECT_F,
    ) {
        let Some(Shape { path, bounds: b }) = self.paths.get(name) else {
            return;
        };
        let unit = ((rect.right - rect.left - 1.8) / (b.right - b.left))
            .min((rect.bottom - rect.top - 1.8) / (b.bottom - b.top));
        let t = Matrix3x2 {
            M11: unit,
            M22: unit,
            M31: (rect.left + rect.right - unit * (b.left + b.right)) * 0.5,
            M32: (rect.top + rect.bottom - unit * (b.top + b.bottom)) * 0.5,
            ..Default::default()
        };
        unsafe {
            let mut old = Matrix3x2::default();
            target.GetTransform(&mut old);
            target.SetTransform(&t);
            target.DrawGeometry(path, brush, 1.8 / unit, &self.stroke);
            target.SetTransform(&old);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn load_all_catalog_paths() {
        let factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).unwrap() };
        let icons = Symbols::new(&factory).unwrap();
        assert_eq!(
            icons.paths.len(),
            include_str!("../assets/icons.txt").lines().count()
        );
        for name in [
            "Brand",
            "Window",
            "OneMic",
            "Eye",
            "MemoryClean",
            "Settings",
            "Refresh",
            "Exit",
        ] {
            assert!(icons.paths.contains_key(name), "Missing tray icon {name}");
        }
        for (name, shape) in &icons.paths {
            let b = shape.bounds;
            assert!(b.bottom > b.top && b.right > b.left, "{name} {b:?}")
        }
    }
}
