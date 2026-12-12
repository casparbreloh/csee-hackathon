use super::Rect;

struct Edge {
    at: f64,
    length: usize,
}

fn edges(counts: &[usize]) -> Vec<Edge> {
    let threshold = (counts.iter().copied().max().unwrap_or_default() / 7).clamp(16, 32);
    let mut peaks = Vec::new();
    let mut i = 0;
    while i < counts.len() {
        if counts[i] < threshold {
            i += 1;
            continue;
        }
        let start = i;
        let mut length = 0;
        while i < counts.len() && counts[i] >= threshold {
            length = length.max(counts[i]);
            i += 1;
        }
        if i - start <= 7 {
            let strong = |&n: &usize| counts[n] * 3 >= length * 2;
            let left = (start..i).find(strong).unwrap_or(start);
            let right = (start..i).rfind(strong).unwrap_or(i - 1);
            peaks.push(Edge {
                at: (left + right) as f64 / 2.,
                length,
            });
        }
    }
    peaks
}

fn offsets(sizes: &[f64]) -> Option<Vec<f64>> {
    if sizes.len() < 2 || sizes.len() > 200 {
        return None;
    }
    let mut total = 0.;
    let mut lines = vec![0.];
    for size in sizes {
        if !size.is_finite() || *size <= 0. {
            return None;
        }
        total += *size;
        lines.push(total);
    }
    Some(lines)
}

fn fits(edges: &[Edge], positions: &[f64], start: f64, scale: f64, span: f64) -> bool {
    positions.iter().all(|position| {
        let expected = start + position * scale;
        let index = edges.partition_point(|edge| edge.at < expected - 2.);
        edges[index..]
            .iter()
            .take_while(|edge| edge.at <= expected + 2.)
            .any(|edge| edge.length as f64 >= span * 0.55)
    })
}

pub fn grid_frame(
    rgba: &[u8],
    width: usize,
    height: usize,
    columns: &[f64],
    rows: &[f64],
) -> Option<Rect> {
    if width == 0 || height == 0 || width.checked_mul(height)?.checked_mul(4)? != rgba.len() {
        return None;
    }
    let cols = offsets(columns)?;
    let rows = offsets(rows)?;
    let across = *cols.last()?;
    let down = *rows.last()?;
    let mut vertical = vec![0; width];
    let mut horizontal = vec![0; height];
    for (y, row) in rgba.chunks_exact(width * 4).enumerate().skip(1) {
        let previous = &rgba[(y - 1) * width * 4..];
        for (x, count) in vertical.iter_mut().enumerate().skip(1) {
            let at = x * 4 + 1;
            let pixel = row[at];
            *count += usize::from(pixel.abs_diff(row[at - 4]) >= 6);
            horizontal[y] += usize::from(pixel.abs_diff(previous[at]) >= 6);
        }
    }
    let xs = edges(&vertical);
    let ys = edges(&horizontal);
    if xs.len() > 256 || ys.len() > 256 {
        return None;
    }
    let mut result = None;
    for (i, left) in xs.iter().enumerate() {
        for right in &xs[i + 1..] {
            let w = right.at - left.at;
            let scale = w / across;
            let h = scale * down;
            if w < 32. || h < 32. || h > height as f64 || !fits(&xs, &cols, left.at, scale, h) {
                continue;
            }
            for top in &ys {
                if fits(&ys, &rows, top.at, scale, w) {
                    if result.is_some() {
                        return None;
                    }
                    result = Some(Rect {
                        x: left.at,
                        y: top.at,
                        width: w,
                        height: h,
                    });
                }
            }
        }
    }
    result
}
