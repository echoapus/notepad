import Foundation

enum QuickOpenRanking {
    static func notes(_ notes: [NoteSummary], matching rawQuery: String) -> [NoteSummary] {
        let query = rawQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return notes.compactMap { note -> (Int, NoteSummary)? in
            if query.isEmpty { return (note.isPinned ? 0 : 1, note) }
            guard let rank = rank(title: note.title.lowercased(), query: query) else { return nil }
            return (rank, note)
        }
        .sorted { left, right in
            if left.0 != right.0 { return left.0 < right.0 }
            if left.1.modifiedUnix != right.1.modifiedUnix { return left.1.modifiedUnix > right.1.modifiedUnix }
            if left.1.title != right.1.title { return left.1.title < right.1.title }
            return left.1.id < right.1.id
        }
        .prefix(50)
        .map { $0.1 }
    }

    private static func rank(title: String, query: String) -> Int? {
        if title == query { return 0 }
        if title.hasPrefix(query) { return 1 }
        var search = title.startIndex..<title.endIndex
        while let match = title.range(of: query, range: search) {
            if match.lowerBound > title.startIndex {
                let previous = title[title.index(before: match.lowerBound)]
                if !previous.isLetter && !previous.isNumber { return 2 }
            }
            search = match.upperBound..<title.endIndex
        }
        if title.contains(query) { return 3 }
        var remaining = title[...]
        for character in query {
            guard let index = remaining.firstIndex(of: character) else { return nil }
            remaining = remaining[remaining.index(after: index)...]
        }
        return 4
    }
}
