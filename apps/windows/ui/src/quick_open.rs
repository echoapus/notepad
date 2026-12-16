use notepad_windows_api::NoteSummary;

pub(crate) fn ranked_notes(notes: &[NoteSummary], query: &str) -> Vec<NoteSummary> {
    let query = query.trim().to_lowercase();
    let mut matches: Vec<_> = notes
        .iter()
        .filter_map(|note| {
            let rank = if query.is_empty() {
                u8::from(!note.is_pinned)
            } else {
                match_rank(&note.title.to_lowercase(), &query)?
            };
            Some((rank, note))
        })
        .collect();
    matches.sort_by(|(left_rank, left), (right_rank, right)| {
        left_rank
            .cmp(right_rank)
            .then_with(|| right.modified_unix.cmp(&left.modified_unix))
            .then_with(|| left.title.cmp(&right.title))
            .then_with(|| left.id.cmp(&right.id))
    });
    matches
        .into_iter()
        .take(50)
        .map(|(_, note)| note.clone())
        .collect()
}

fn match_rank(title: &str, query: &str) -> Option<u8> {
    if title == query {
        Some(0)
    } else if title.starts_with(query) {
        Some(1)
    } else if title.match_indices(query).any(|(index, _)| {
        title[..index]
            .chars()
            .next_back()
            .is_some_and(|character| !character.is_alphanumeric())
    }) {
        Some(2)
    } else if title.contains(query) {
        Some(3)
    } else if is_subsequence(title, query) {
        Some(4)
    } else {
        None
    }
}

fn is_subsequence(title: &str, query: &str) -> bool {
    let mut title = title.chars();
    query
        .chars()
        .all(|character| title.by_ref().any(|part| part == character))
}

#[cfg(test)]
mod tests {
    use super::ranked_notes;
    use notepad_windows_api::NoteSummary;

    #[test]
    fn ranks_match_types_then_recency_and_limits_results() {
        let note = |title: &str, modified_unix| NoteSummary {
            id: title.into(),
            title: title.into(),
            modified_unix,
            ..NoteSummary::default()
        };
        let notes = vec![
            note("forest", 9),
            note("Focus", 1),
            note("FO", 2),
            note("Notes for today", 3),
            note("x fo", 4),
            note("f-o", 5),
            note("foo", 6),
        ];
        let titles: Vec<_> = ranked_notes(&notes, "fo")
            .into_iter()
            .map(|note| note.title)
            .collect();
        assert_eq!(
            titles.join(","),
            "FO,forest,foo,Focus,x fo,Notes for today,f-o"
        );

        let mut many: Vec<_> = (0..60).map(|time| note(&time.to_string(), time)).collect();
        let recent = ranked_notes(&many, "");
        assert_eq!(recent.len(), 50);
        assert_eq!(recent[0].modified_unix, 59);
        assert_eq!(recent[49].modified_unix, 10);
        many[0].is_pinned = true;
        assert_eq!(ranked_notes(&many, "")[0].modified_unix, 0);
    }
}
