//! Aligning the items' slot-key sequences so the same structural slot in every item becomes one
//! column.

/// Most columns the template may grow to; slots beyond are dropped.
pub(crate) const MAX_COLUMNS: usize = 200;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Alignment {
    pub columns: usize,
    /// For each sequence, the column of each of its slots (`None`: dropped).
    pub rows: Vec<Vec<Option<usize>>>,
}

#[expect(
    clippy::many_single_char_names,
    reason = "the alignment's lengths and indices, named as the algorithm names them"
)]
pub(crate) fn align(seqs: &[Vec<u64>]) -> Alignment {
    let Some(seed) = (0..seqs.len()).max_by_key(|&i| (seqs[i].len(), std::cmp::Reverse(i))) else {
        return Alignment {
            columns: 0,
            rows: Vec::new(),
        };
    };
    // (key, column id); ids are stable while positions shift.
    let mut template: Vec<(u64, usize)> = seqs[seed]
        .iter()
        .take(MAX_COLUMNS)
        .copied()
        .zip(0..)
        .collect();
    let mut next_id = template.len();
    let mut ids: Vec<Vec<Option<usize>>> = vec![Vec::new(); seqs.len()];
    ids[seed] = (0..seqs[seed].len())
        .map(|i| (i < MAX_COLUMNS).then_some(i))
        .collect();

    for (r, seq) in seqs.iter().enumerate() {
        if r == seed {
            continue;
        }
        let (n, m) = (seq.len(), template.len());
        let w = m + 1;
        // lcs[i * w + j]: LCS length of seq[i..] and template[j..].
        let mut lcs = vec![0u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                lcs[i * w + j] = if seq[i] == template[j].0 {
                    lcs[(i + 1) * w + j + 1] + 1
                } else {
                    lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
                };
            }
        }
        let mut merged = Vec::with_capacity(m + n);
        let mut row = vec![None; n];
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n
                && j < m
                && seq[i] == template[j].0
                && lcs[i * w + j] == lcs[(i + 1) * w + j + 1] + 1
            {
                row[i] = Some(template[j].1);
                merged.push(template[j]);
                i += 1;
                j += 1;
            } else if i < n && (j == m || lcs[(i + 1) * w + j] >= lcs[i * w + j + 1]) {
                if next_id < MAX_COLUMNS {
                    merged.push((seq[i], next_id));
                    row[i] = Some(next_id);
                    next_id += 1;
                }
                i += 1;
            } else {
                merged.push(template[j]);
                j += 1;
            }
        }
        template = merged;
        ids[r] = row;
    }

    let mut position = vec![0; next_id];
    for (p, &(_, id)) in template.iter().enumerate() {
        position[id] = p;
    }
    let rows = ids
        .into_iter()
        .map(|row| row.into_iter().map(|c| c.map(|id| position[id])).collect())
        .collect();
    Alignment {
        columns: template.len(),
        rows,
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/unit/parsers/records/outputs/records/fields/align.rs"]
mod tests;
