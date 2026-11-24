//! Single-linkage clustering of values on a line.

/// Groups `items` (sorted by `price` first) so that neighbours closer than or equal to `gap`
/// share a group.
pub(super) fn single_linkage<T>(
    mut items: Vec<T>,
    price: impl Fn(&T) -> f64,
    gap: f64,
) -> Vec<Vec<T>> {
    items.sort_by(|a, b| price(a).total_cmp(&price(b)));
    let mut groups: Vec<Vec<T>> = Vec::new();
    for item in items {
        match groups.last_mut() {
            Some(group) if group.last().is_some_and(|l| price(&item) - price(l) <= gap) => {
                group.push(item);
            }
            _ => groups.push(vec![item]),
        }
    }
    groups
}
