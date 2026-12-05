//! k-means clustering and 2D projection of embedding vectors.

use crate::gorand::GoRand;

/// Palette of distinct colors for graph clusters.
pub const CLUSTER_COLORS: [&str; 10] = [
    "#6366f1", "#10b981", "#f59e0b", "#ef4444", "#8b5cf6", "#06b6d4", "#ec4899", "#84cc16",
    "#f97316", "#14b8a6",
];

const KMEANS_SEED: i64 = 42;
const KMEANS_MAX_ITERATIONS: usize = 50;

/// Runs simple k-means (fixed seed, at most 50 iterations) and returns the
/// cluster index of each vector. If `embeddings.len() <= k`, all get cluster 0.
pub fn assign_clusters(embeddings: &[Vec<f32>], k: usize) -> Vec<usize> {
    let n = embeddings.len();
    if n == 0 {
        return Vec::new();
    }
    if n <= k {
        return vec![0; n];
    }

    let dim = embeddings[0].len();
    let mut assignments = vec![0_usize; n];

    let mut rng = GoRand::new(KMEANS_SEED);
    let perm = rng.perm(n);
    let mut centroids: Vec<Vec<f32>> = perm
        .iter()
        .take(k)
        .map(|&p| {
            let mut c = vec![0.0_f32; dim];
            for (dst, src) in c.iter_mut().zip(&embeddings[p]) {
                *dst = *src;
            }
            c
        })
        .collect();

    for _ in 0..KMEANS_MAX_ITERATIONS {
        let mut changed = false;
        for (i, vec) in embeddings.iter().enumerate() {
            let mut best = 0;
            let mut best_dist = f32::MAX;
            for (c, centroid) in centroids.iter().enumerate() {
                let d = euclidean_dist(vec, centroid);
                if d < best_dist {
                    best_dist = d;
                    best = c;
                }
            }
            if assignments[i] != best {
                assignments[i] = best;
                changed = true;
            }
        }

        if !changed {
            break;
        }

        let mut counts = vec![0_usize; k];
        let mut new_centroids = vec![vec![0.0_f32; dim]; k];
        for (i, vec) in embeddings.iter().enumerate() {
            let c = assignments[i];
            counts[c] += 1;
            for (acc, v) in new_centroids[c].iter_mut().zip(vec) {
                *acc += *v;
            }
        }
        for (c, centroid) in centroids.iter_mut().enumerate() {
            if counts[c] > 0 {
                for (d, slot) in centroid.iter_mut().enumerate() {
                    *slot = new_centroids[c][d] / counts[c] as f32;
                }
            }
        }
    }

    assignments
}

/// Projects embeddings to 2D using the two highest-variance dimensions,
/// normalized to `[100, 900] x [100, 700]`.
pub fn project_2d(embeddings: &[Vec<f32>]) -> Vec<[f64; 2]> {
    let n = embeddings.len();
    if n == 0 {
        return Vec::new();
    }

    let at = |vec: &[f32], d: usize| f64::from(vec.get(d).copied().unwrap_or(0.0));

    let dim = embeddings[0].len();
    if dim <= 2 {
        let points = embeddings
            .iter()
            .map(|vec| {
                let y = if vec.len() > 1 { at(vec, 1) } else { 0.0 };
                [at(vec, 0), y]
            })
            .collect();
        return normalize_points(points);
    }

    let mut mean = vec![0.0_f64; dim];
    for vec in embeddings {
        for (d, v) in vec.iter().enumerate().take(dim) {
            mean[d] += f64::from(*v) / n as f64;
        }
    }

    let mut variance = vec![0.0_f64; dim];
    for vec in embeddings {
        for (d, v) in vec.iter().enumerate().take(dim) {
            let diff = f64::from(*v) - mean[d];
            variance[d] += diff * diff;
        }
    }

    let (mut d1, mut d2) = (0_usize, 1_usize);
    if variance[d2] > variance[d1] {
        std::mem::swap(&mut d1, &mut d2);
    }
    for d in 2..dim {
        if variance[d] > variance[d1] {
            d2 = d1;
            d1 = d;
        } else if variance[d] > variance[d2] {
            d2 = d;
        }
    }

    let points = embeddings
        .iter()
        .map(|vec| [at(vec, d1) - mean[d1], at(vec, d2) - mean[d2]])
        .collect();
    normalize_points(points)
}

fn normalize_points(mut points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let Some(first) = points.first().copied() else {
        return points;
    };
    let (mut min_x, mut max_x) = (first[0], first[0]);
    let (mut min_y, mut max_y) = (first[1], first[1]);
    for p in &points {
        if p[0] < min_x {
            min_x = p[0];
        }
        if p[0] > max_x {
            max_x = p[0];
        }
        if p[1] < min_y {
            min_y = p[1];
        }
        if p[1] > max_y {
            max_y = p[1];
        }
    }
    let mut range_x = max_x - min_x;
    let mut range_y = max_y - min_y;
    if range_x == 0.0 {
        range_x = 1.0;
    }
    if range_y == 0.0 {
        range_y = 1.0;
    }

    for p in &mut points {
        p[0] = ((p[0] - min_x) / range_x) * 800.0 + 100.0;
        p[1] = ((p[1] - min_y) / range_y) * 600.0 + 100.0;
    }
    points
}

fn euclidean_dist(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = 0.0_f32;
    for (x, y) in a.iter().zip(b) {
        let d = x - y;
        sum += d * d;
    }
    (f64::from(sum).sqrt()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gorand::GoRand;

    #[test]
    fn assign_clusters_separates_groups() {
        let embeddings = vec![
            vec![1.0, 0.0, 0.0, 0.0],
            vec![0.9, 0.1, 0.0, 0.0],
            vec![0.0, 0.0, 1.0, 0.0],
            vec![0.0, 0.1, 0.9, 0.0],
        ];
        let clusters = assign_clusters(&embeddings, 2);
        assert_eq!(clusters.len(), 4);
        assert_eq!(clusters[0], clusters[1]);
        assert_eq!(clusters[2], clusters[3]);
        assert_ne!(clusters[0], clusters[2]);
    }

    #[test]
    fn project_2d_returns_pairs() {
        let embeddings = vec![
            vec![1.0, 0.0, 0.0],
            vec![0.0, 1.0, 0.0],
            vec![0.0, 0.0, 1.0],
        ];
        assert_eq!(project_2d(&embeddings).len(), 3);
    }

    #[test]
    fn assign_clusters_too_few_points() {
        assert_eq!(assign_clusters(&[vec![1.0, 0.0]], 3), vec![0]);
        assert!(assign_clusters(&[], 3).is_empty());
    }

    #[test]
    fn go_rand_perm_matches_go() {
        // Printed by Go: rand.New(rand.NewSource(42)).Perm(n).
        let mut rng = GoRand::new(42);
        assert_eq!(rng.perm(10), [7, 5, 8, 9, 2, 1, 6, 0, 3, 4]);
        let mut rng = GoRand::new(42);
        assert_eq!(
            rng.perm(37),
            [
                12, 5, 14, 23, 19, 17, 6, 32, 30, 4, 3, 11, 18, 22, 31, 2, 0, 1, 21, 24, 33, 7, 35,
                27, 20, 25, 28, 9, 8, 36, 10, 26, 16, 13, 29, 15, 34
            ]
        );
    }

    fn pseudo_embeddings() -> Vec<Vec<f32>> {
        let mut x = 12345_u32;
        (0..12)
            .map(|_| {
                (0..6)
                    .map(|_| {
                        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        (x >> 8) as f32 / (1_u32 << 24) as f32
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    #[allow(clippy::excessive_precision)]
    fn kmeans_and_projection_match_go() {
        let embs = pseudo_embeddings();
        assert_eq!(
            assign_clusters(&embs, 3),
            [1, 2, 1, 2, 1, 1, 0, 0, 2, 1, 0, 2]
        );
        let want = [
            [108.01714094290944, 670.52334027750862],
            [557.88891476515505, 100.0],
            [156.3370026859144, 333.8210539102264],
            [900.0, 351.13791444823767],
            [452.10708614370066, 132.07066580388246],
            [100.0, 449.54237808641022],
            [753.64478553495019, 700.0],
            [649.77147825506006, 683.00327712535238],
            [707.90022503947887, 451.55429792563797],
            [268.25336779253632, 415.46561525968684],
            [877.05690211932927, 523.10213473958038],
            [764.96506861639955, 151.87769871093656],
        ];
        let got = project_2d(&embs);
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert_eq!(g, &w);
        }
    }
}
