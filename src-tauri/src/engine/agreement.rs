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

/// Percentile intervals over independent *works*, never over repeated calls.
/// Runtime is bounded by the resampling budget; historic reports are not modified.
pub fn passport_intervals(pairs: &[Pair]) -> Json {
    const SEED: u32 = 20481217;
    const BUDGET: usize = 2_000_000;
    let n = pairs.len();
    let mut out = Json::obj().with("n", n).with("seed", SEED as i64)
        .with("level", 0.95).with("method", "paired-work-percentile-v1");
    if n < 5 {
        return out.with("resamples", 0).with("note",
            "Меньше пяти работ с оценкой первого прогона. Интервалы не рассчитаны.");
    }
    let reps = (BUDGET / n).min(2000);
    if reps < 400 {
        return out.with("resamples", 0).with("note",
            "Набор превышает бюджет локального расчёта (2 млн выборок); интервал не рассчитан.");
    }
    let mut errors: Vec<_> = pairs.iter().map(|p| p.error()).collect();
    errors.sort_by(f64::total_cmp);
    let mut rng = u64::from(SEED);
    let mut samples = [Vec::with_capacity(reps), Vec::with_capacity(reps), Vec::with_capacity(reps)];
    for _ in 0..reps {
        let (mut absolute, mut signed, mut exact) = (0., 0., 0usize);
        for _ in 0..n {
            // SplitMix64, fixed recipe for replay on Windows and Linux; not for security.
            rng = rng.wrapping_add(0x9e3779b97f4a7c15);
            let mut z = rng;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
            let draw = z ^ (z >> 31);
            let error = errors[((u128::from(draw) * n as u128) >> 64) as usize];
            absolute += error.abs();
            signed += error;
            exact += usize::from(error.abs() < 1e-9);
        }
        samples[0].push(absolute / n as f64);
        samples[1].push(signed / n as f64);
        samples[2].push(100. * exact as f64 / n as f64);
    }
    for (field, mut values) in ["mae", "bias", "exact"].into_iter().zip(samples) {
        values.sort_by(f64::total_cmp);
        let percentile = |p: f64| {
            let at = (reps - 1) as f64 * p;
            values[at.floor() as usize] * (1. - at.fract()) + values[at.ceil() as usize] * at.fract()
        };
        out.set(field, Json::obj().with("low", percentile(0.025)).with("high", percentile(0.975)));
    }
    let note = if n < 20 {
        "Малая выборка: границы неустойчивы."
    } else {
        "Интервалы описывают разброс на этом наборе, а не качество на других группах."
    };
    out.with("resamples", reps).with("note", note)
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
    fn bootstrap_by_work_is_reproducible_and_clarifies_limits() {
        let a = pair(3., 4.);
        assert_eq!(passport_intervals(&[a; 4]).get("resamples").as_f64(), Some(0.));
        assert!(passport_intervals(&[a; 4]).get("mae").is_null());
        let same = passport_intervals(&[a; 8]);
        near(same.get("mae").get("low"), 1.);
        near(same.get("mae").get("high"), 1.);
        let mut varied = [a, pair(4.,3.), pair(4.,4.), a, pair(5.,3.), pair(2.,2.)];
        let ci = passport_intervals(&varied);
        varied.reverse();
        assert_eq!(ci, passport_intervals(&varied));
        assert!(ci.get("bias").get("low").as_f64().unwrap() < 0.);
        assert!(ci.get("bias").get("high").as_f64().unwrap() > 0.);
        assert_eq!(ci.get("resamples").as_f64(), Some(2000.));
        assert_eq!(passport_intervals(&vec![a; 5001]).get("resamples").as_f64(), Some(0.));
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
