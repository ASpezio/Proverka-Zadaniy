//! Метрики по независимым работам. Повторы не увеличивают размер выборки.
use super::json::Json;

#[derive(Clone, Copy, Debug)]
pub struct Pair {
    pub teacher: f64,
    pub model: f64,
    pub confidence: Option<f64>,
    pub spread: Option<f64>,
}

impl Pair {
    fn error(self) -> f64 {
        self.model - self.teacher
    }
}

/// Отправляем на разбор при уверенности ниже порога. Максимизируем
/// чувствительность + специфичность − 1 (индекс Юдена) для ошибок от балла.
/// При равенстве оставляем меньший порог, то есть меньше ручных проверок.
fn recommendation(pairs: &[Pair]) -> Json {
    let mut scores: Vec<_> = pairs.iter().filter_map(|p| p.confidence.map(|c| (c, p.error().abs() >= 1.0))).collect();
    let n = scores.len();
    let positives = scores.iter().filter(|x| x.1).count();
    let negatives = n - positives;
    let mut result = Json::obj().with("n", n).with("misses", positives);
    if n < 5 || positives == 0 || negatives == 0 {
        return result.with(
            "note",
            "Для порога нужны хотя бы пять оценок с уверенностью, в том числе с ошибкой от балла и с меньшей ошибкой.",
        );
    }
    scores.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut tp, mut fp, mut best) = (0, 0, 0.0);
    for (i, &(score, miss)) in scores.iter().enumerate() {
        if i > 0 && scores[i - 1].0 < score {
            let j = tp as f64 / positives as f64 - fp as f64 / negatives as f64;
            if j > best + 1e-10 {
                best = j;
                result.set("threshold", score);
                result.set("flagged", tp + fp);
                result.set("caught", tp);
            }
        }
        if miss {
            tp += 1;
        } else {
            fp += 1;
        }
    }
    if best == 0.0 {
        result.set("note", "Уверенность не отделяет крупные ошибки. Порог не рекомендован.");
    }
    result
}

pub fn metrics(pairs: &[Pair]) -> Json {
    let n = pairs.len() as f64;
    let mut out = Json::obj().with("n", pairs.len()).with("recommendation", recommendation(pairs));
    if pairs.is_empty() {
        return out;
    }
    let mut observed = 0.0;
    let mut absolute = 0.0;
    let mut signed = 0.0;
    let mut exact = 0;
    let mut spread = 0.0;
    let mut repeated = 0;
    // Ожидаемые квадратичные потери по произведению маргинальных
    // распределений. Делитель весов (5−2)² сокращается. Шаг 0,5 сохраняется.
    let mean_teacher = pairs.iter().map(|p| p.teacher).sum::<f64>() / n;
    let mut expected = 0.0;
    for p in pairs {
        let d = p.error();
        absolute += d.abs();
        signed += d;
        exact += usize::from(d.abs() < 1e-9);
        observed += d * d;
        expected += (p.teacher - mean_teacher).powi(2) + (p.model - mean_teacher).powi(2);
        if let Some(s) = p.spread {
            spread += s;
            repeated += 1;
        }
    }
    out.set("mae", absolute / n);
    out.set("bias", signed / n);
    out.set("exact", 100.0 * exact as f64 / n);
    out.set("kappa", (expected > 1e-10).then(|| 1.0 - observed / expected));
    out.set("spread", (repeated > 0).then(|| spread / repeated as f64));
    out.set("repeated", repeated);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair(t: f64, m: f64) -> Pair {
        Pair {
            teacher: t,
            model: m,
            confidence: None,
            spread: None,
        }
    }
    fn near(x: &Json, y: f64) {
        assert!((x.as_f64().unwrap() - y).abs() < 1e-8);
    }
    #[test]
    fn mae_bias_and_half_grades() {
        let mut a = pair(3.5, 4.0);
        a.spread = Some(0.5);
        let m = metrics(&[a, pair(5., 3.), pair(2., 2.)]);
        near(m.get("mae"), 2.5 / 3.);
        near(m.get("bias"), -0.5);
        near(m.get("exact"), 100. / 3.);
        near(m.get("spread"), 0.5);
        assert!(metrics(&[]).get("mae").is_null());
    }
    #[test]
    fn quadratic_kappa() {
        near(metrics(&[pair(2., 2.), pair(4.5, 4.5)]).get("kappa"), 1.);
        near(metrics(&[pair(2., 5.), pair(5., 2.)]).get("kappa"), -1.);
        // Сумма квадратов ошибок 1, ожидаемая сумма по всем девяти парам 21 / 3.
        near(metrics(&[pair(2., 2.), pair(3., 3.), pair(4., 5.)]).get("kappa"), 1. - 1. / 7.);
        near(metrics(&[pair(2., 3.), pair(4., 3.)]).get("kappa"), 0.);
        assert!(metrics(&[pair(4., 4.)]).get("kappa").is_null());
        assert!(metrics(&[]).get("kappa").is_null());
    }
    #[test]
    fn confidence_threshold_groups_ties() {
        let rows: Vec<_> = [0.2, 0.2, 0.7, 0.8, 0.9]
            .into_iter()
            .map(|c| Pair {
                confidence: Some(c),
                ..pair(4., if c < 0.7 { 2. } else { 4. })
            })
            .collect();
        let r = recommendation(&rows);
        near(r.get("threshold"), 0.7);
        near(r.get("caught"), 2.);
        assert!(recommendation(&rows[..3]).get("threshold").is_null());
    }
}
