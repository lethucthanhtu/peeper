//! Metrics of one seed and the aligned text table over many seeds.

/// One measured number. `value` is `None` when the seed gave no sample (for example precision
/// with no prediction), so that a missing number never shows up as a zero.
#[derive(Clone, Debug, PartialEq)]
pub struct Metric {
    /// Section the row is printed under.
    pub group: &'static str,
    /// Row name.
    pub label: &'static str,
    /// Unit shown next to the name.
    pub unit: &'static str,
    /// The measurement, if any.
    pub value: Option<f64>,
}

/// Every metric of one seed, in print order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeedReport {
    metrics: Vec<Metric>,
}

impl SeedReport {
    /// Adds a row. A NaN or infinite value counts as "no sample".
    pub fn push(
        &mut self,
        group: &'static str,
        label: &'static str,
        unit: &'static str,
        value: Option<f64>,
    ) {
        let value = value.filter(|v| v.is_finite());
        self.metrics.push(Metric {
            group,
            label,
            unit,
            value,
        });
    }

    /// The rows in print order.
    pub fn metrics(&self) -> &[Metric] {
        &self.metrics
    }

    /// The value of the first row called `label`.
    #[cfg(test)]
    pub fn get(&self, label: &str) -> Option<f64> {
        self.metrics
            .iter()
            .find(|m| m.label == label)
            .and_then(|m| m.value)
    }
}

/// The share `a / b`, `None` when `b` is zero.
pub fn ratio(a: usize, b: usize) -> Option<f64> {
    (b > 0).then(|| a as f64 / b as f64)
}

/// Mean of the values, `None` for an empty list.
pub fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

/// One row over all seeds.
struct Row {
    group: &'static str,
    label: &'static str,
    unit: &'static str,
    values: Vec<f64>,
}

/// Prints the table of `reports` (one per seed) as aligned plain text: per row the number of
/// seeds that had a sample, then mean, minimum and maximum over those seeds.
pub fn table(reports: &[SeedReport]) -> String {
    let Some(first) = reports.first() else {
        return String::new();
    };
    let mut rows: Vec<Row> = first
        .metrics()
        .iter()
        .map(|m| Row {
            group: m.group,
            label: m.label,
            unit: m.unit,
            values: Vec::new(),
        })
        .collect();
    for report in reports {
        for (row, m) in rows.iter_mut().zip(report.metrics()) {
            row.values.extend(m.value);
        }
    }
    let width = rows.iter().map(|r| r.label.len()).max().unwrap_or(0);
    let mut out = String::new();
    let mut group = "";
    for row in &rows {
        if row.group != group {
            group = row.group;
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!(
                "{group}\n  {:<width$}  {:>6}  {:>3}  {:>9}  {:>9}  {:>9}\n",
                "metric", "unit", "n", "mean", "min", "max"
            ));
        }
        out.push_str(&row_line(row, width));
    }
    out
}

fn row_line(row: &Row, width: usize) -> String {
    let label = row.label;
    let unit = row.unit;
    let n = row.values.len();
    if n == 0 {
        return format!(
            "  {label:<width$}  {unit:>6}  {n:>3}  {:>9}  {:>9}  {:>9}\n",
            "-", "-", "-"
        );
    }
    let mean = row.values.iter().sum::<f64>() / n as f64;
    let min = row.values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = row.values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    format!("  {label:<width$}  {unit:>6}  {n:>3}  {mean:>9.2}  {min:>9.2}  {max:>9.2}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_finite_values_become_no_sample() {
        let mut r = SeedReport::default();
        r.push("g", "a", "%", Some(f64::NAN));
        r.push("g", "b", "%", Some(2.0));
        assert_eq!(r.get("a"), None);
        assert_eq!(r.get("b"), Some(2.0));
    }

    #[test]
    fn table_shows_dash_for_rows_without_samples() {
        let mut r = SeedReport::default();
        r.push("g", "a", "%", None);
        r.push("g", "b", "m", Some(1.5));
        let t = table(&[r]);
        assert!(t.contains("1.50"));
        assert!(
            t.lines()
                .any(|l| l.trim_start().starts_with("a ") && l.contains('-'))
        );
    }
}
