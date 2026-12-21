const LONGEST_DIFF_TABLE: usize = 4_000_000;

/// Compare unescaped lines. Each pair contains a marker (`-` for removed,
/// `+` for added or a space for unchanged) and the original line.
/// After trimming common ends, show the old lines followed by the new ones
/// if the product of the remaining line counts exceeds four million.
pub fn line_diff<'a>(old: &'a str, new: &'a str) -> impl Iterator<Item = (char, &'a str)> {
    let old: Vec<_> = old.split('\n').collect();
    let new: Vec<_> = new.split('\n').collect();
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut lines = Vec::new();
    lines.extend(old[..start].iter().map(|&line| (' ', line)));
    changes(
        &old[start..old.len() - end],
        &new[start..new.len() - end],
        &mut lines,
    );
    lines.extend(old[old.len() - end..].iter().map(|&line| (' ', line)));
    lines.into_iter()
}

fn changes<'a>(old: &[&'a str], new: &[&'a str], lines: &mut Vec<(char, &'a str)>) {
    if old.is_empty() || new.is_empty() || old.len().saturating_mul(new.len()) > LONGEST_DIFF_TABLE
    {
        lines.extend(old.iter().map(|&line| ('-', line)));
        lines.extend(new.iter().map(|&line| ('+', line)));
        return;
    }
    let width = new.len() + 1;
    let mut common = vec![0_u32; (old.len() + 1) * width];
    for (i, old_line) in old.iter().enumerate().rev() {
        for (j, new_line) in new.iter().enumerate().rev() {
            common[i * width + j] = if old_line == new_line {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            lines.push((' ', old[i]));
            i += 1;
            j += 1;
        } else if j == new.len()
            || (i < old.len() && common[(i + 1) * width + j] >= common[i * width + j + 1])
        {
            lines.push(('-', old[i]));
            i += 1;
        } else {
            lines.push(('+', new[j]));
            j += 1;
        }
    }
}
