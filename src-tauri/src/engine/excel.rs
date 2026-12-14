//! Контрольные подстановки. Каждая строка эталона — отдельный опыт на неизменной книге.
use super::{calc, docview, json::Json};
use std::collections::{BTreeMap, HashMap, HashSet};

type Values = BTreeMap<String, f64>;
pub struct Case {
    sheet: String,
    inputs: Values,
    targets: Values,
}

fn values(s: &str) -> Result<Values, String> {
    let mut out = Values::new();
    for pair in s.split(';').filter(|v| !v.trim().is_empty()) {
        let (addr, value) = pair.split_once('=').ok_or("нужна пара A1=число")?;
        let addr = addr.trim().to_ascii_uppercase().replace('$', "");
        let (x, y) = docview::cell_pos(&addr).ok_or("нужен адрес вида A1")?;
        let key = format!("{}{y}", docview::col_letters(x));
        let v = value
            .trim()
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or("ожидается конечное число")?;
        if out.insert(key, v).is_some() {
            return Err("повтор адреса".into());
        }
    }
    if out.is_empty() || out.len() > 32 {
        return Err("укажите от 1 до 32 ячеек".into());
    }
    Ok(out)
}

pub fn cases(src: &str) -> Result<Vec<Case>, String> {
    let mut result = vec![];
    for (n, line) in src.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let parse = || -> Result<Case, String> {
            let (left, right) = line
                .split_once("->")
                .or_else(|| line.split_once('→'))
                .ok_or("отделите результаты знаком ->")?;
            let (sheet, input) = left.split_once('|').unwrap_or(("", left));
            let inputs = values(input)?;
            let targets = values(right)?;
            if inputs.keys().any(|k| targets.contains_key(k)) {
                return Err("результат совпадает с входной ячейкой".into());
            }
            Ok(Case {
                sheet: sheet.trim().into(),
                inputs,
                targets,
            })
        };
        result.push(parse().map_err(|e| format!("Excel, строка {}: {e}", n + 1))?);
        if result.len() > 30 {
            return Err("Слишком много контрольных наборов (до 30)".into());
        }
    }
    Ok(result)
}

struct Trial<'a> {
    cells: &'a HashMap<String, String>,
    inputs: &'a Values,
    memo: HashMap<String, (f64, bool)>,
    visiting: HashSet<String>,
    budget: usize,
}
impl Trial<'_> {
    fn get(&mut self, addr: &str) -> Result<(f64, bool), String> {
        if let Some(&v) = self.inputs.get(addr) {
            return Ok((v, true));
        }
        if let Some(&v) = self.memo.get(addr) {
            return Ok(v);
        }
        if self.visiting.len() >= 24 {
            return Err("слишком длинная цепочка вычислений".into());
        }
        if !self.visiting.insert(addr.into()) {
            return Err(format!("циклическая ссылка {addr}"));
        }
        let result = self.compute(addr);
        self.visiting.remove(addr);
        if let Ok(v) = result {
            self.memo.insert(addr.into(), v);
        }
        result
    }
    fn compute(&mut self, addr: &str) -> Result<(f64, bool), String> {
        let s = self.cells.get(addr).map(String::as_str).unwrap_or("");
        let Some(src) = s.strip_prefix('=') else {
            if s.is_empty() {
                return Err(format!("пустая ячейка {addr}"));
            }
            return s
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| (v, false))
                .ok_or_else(|| format!("{addr} не число"));
        };
        let (formula, refs) = calc::excel_formula(src)?;
        self.budget = self
            .budget
            .checked_sub(1 + refs.len())
            .ok_or("слишком много зависимостей")?;
        let mut cx = calc::Ctx {
            topics: &[],
            names: HashMap::new(),
            viol: HashMap::new(),
        };
        let mut dependent = false;
        for key in refs {
            let (v, input) = self.get(&key)?;
            dependent |= input;
            cx.names.insert(key.to_ascii_lowercase(), Some(v));
        }
        let v = formula.eval(&cx)?.ok_or("неопределённый результат")?;
        Ok((v, dependent))
    }
}

pub fn check(bytes: &[u8], cases: &[Case], tol: f64) -> Vec<Json> {
    let mut out = vec![];
    let mut sheets = HashMap::new();
    for (i, c) in cases.iter().enumerate() {
        let sheet = sheets
            .entry(&c.sheet)
            .or_insert_with(|| docview::numeric_sheet(bytes, &c.sheet));
        let cells = match sheet {
            Ok(data) => data,
            Err(e) => {
                out.push(
                    Json::obj()
                        .with("status", "review")
                        .with("message", format!("Набор {}: {e}", i + 1)),
                );
                continue;
            }
        };
        let mut trial = Trial {
            cells,
            inputs: &c.inputs,
            memo: HashMap::new(),
            visiting: HashSet::new(),
            budget: 32000,
        };
        for (addr, expected) in &c.targets {
            let (status, result) = if !cells.get(addr).is_some_and(|s| s.starts_with('=')) {
                ("fail", "нет формулы в целевой ячейке".to_string())
            } else {
                match trial.get(addr) {
                    Ok((_, false)) => (
                        "fail",
                        "формула не ссылается на контрольные входы".to_string(),
                    ),
                    Ok((v, true)) => (
                        if (v - expected).abs() <= tol {
                            "pass"
                        } else {
                            "fail"
                        },
                        format!("получено {v}, ожидалось {expected}"),
                    ),
                    Err(e) => ("review", e),
                }
            };
            let sheet = if c.sheet.is_empty() {
                "первый лист"
            } else {
                &c.sheet
            };
            // Адрес в отчёте не зависит от текста пояснения. Пустое имя — первый лист.
            out.push(Json::obj()
                .with("status", status)
                .with("sheet", c.sheet.as_str())
                .with("cell", addr.as_str())
                .with("message", format!("Набор {} · {sheet} · {addr}: {result}", i + 1)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn book() -> Vec<u8> {
        let mut z = super::super::zip::ZipWriter::new();
        z.add_str(
            "xl/workbook.xml",
            r#"<workbook><sheets><sheet name="Расчёт" r:id="r1"/></sheets></workbook>"#,
        );
        z.add_str("xl/_rels/workbook.xml.rels",r#"<Relationships><Relationship Id="r1" Target="worksheets/sheet1.xml"/></Relationships>"#);
        z.add_str("xl/worksheets/sheet1.xml",r#"<worksheet><sheetData>
        <row r="1"><c r="A1"><v>123</v></c><c r="B1"><v>1</v></c>
        <c r="C1"><f t="shared" si="0">$A1*B1</f><v>999</v></c>
        <c r="D1"><f>ROUND(SUM(C1:C2)/2,2)</f><v>999</v></c>
        <c r="E1"><f>IF(A1&gt;0,2,3)</f></c><c r="F1"><v>5</v></c>
        <c r="G1"><f>2+3</f></c><c r="H1"><f>H1+1</f></c><c r="I1"><f>VLOOKUP(A1,B1:C1,2)</f></c></row>
        <row r="2"><c r="A2"><v>2</v></c><c r="B2"><v>4</v></c><c r="C2"><f t="shared" si="0"/></c></row>
        </sheetData></worksheet>"#);
        z.finish()
    }
    #[test]
    fn recalculates_without_cache_or_mutation() {
        let b = book();
        let c = cases("Расчёт | A1=2;B1=3 -> D1=7;E1=2\nA1=-3,5 -> D1=2,25; E1=3\nA1=2 -> D1=999")
            .unwrap();
        let rows = check(&b, &c, 0.00001);
        assert_eq!(
            rows.iter()
                .map(|r| r.get("status").str_or(""))
                .collect::<Vec<_>>(),
            ["pass", "pass", "pass", "pass", "fail"],
            "{rows:?}"
        );
        assert_eq!(rows[0].get("sheet").as_str(), Some("Расчёт"));
        assert_eq!(rows[4].get("sheet").as_str(), Some(""));
        assert_eq!(rows[4].get("cell").as_str(), Some("D1"));
        assert_eq!(b, book());
    }
    #[test]
    fn rejects_constants_but_flags_unsupported_and_cycles() {
        let c = cases("A1=1 -> F1=5;G1=5;H1=0;I1=5").unwrap();
        let rows = check(&book(), &c, 0.);
        assert_eq!(
            rows.iter()
                .map(|r| r.get("status").str_or(""))
                .collect::<Vec<_>>(),
            ["fail", "fail", "review", "review"]
        );
        for invalid in [
            "A1=1 -> A1=1",
            "A1=NaN -> B1=0",
            "A0=1 -> B1=0",
            "A1=1;A1=2 -> B1=3",
        ] {
            assert!(cases(invalid).is_err());
        }
    }
}
