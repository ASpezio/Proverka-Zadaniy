//! Расчётные столбцы журнала: формула над оценками студента.
//!
//! Пишется по-русски, как в Excel: `сред(работы; тесты)`, `0,6*работы + 0,4*тесты`,
//! `оценка(все)`, `сумма(ПР1:ПР5)`, `если(долги > 0; 2; оценка(все))`, `[Тест 1] + 1`.
//! Пустые оценки пропускаются функциями (`сред`, `сумма`…), а в арифметике дают пустую ячейку.

use std::collections::HashMap;

/// Что знает формула о студенте.
pub struct Ctx<'a> {
    /// темы по порядку журнала: код → оценка
    pub topics: &'a [(String, Option<f64>, String)],
    /// именованные значения: работы, тесты, все, сдано, долги, свои средние, прошлые столбцы…
    pub names: HashMap<String, Option<f64>>,
    /// нарушения по темам: норм. код → «ai» | «plagiarism»
    pub viol: HashMap<String, String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Op(String),
    LParen,
    RParen,
    Sep,
    Colon,
}

pub fn norm(s: &str) -> String {
    s.trim().to_lowercase().replace('ё', "е").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn lex(src: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).map(|x| x.is_ascii_digit()).unwrap_or(false)) {
            let mut s = String::new();
            while i < c.len() && (c[i].is_ascii_digit() || ((c[i] == ',' || c[i] == '.') && c.get(i + 1).map(|x| x.is_ascii_digit()).unwrap_or(false) && !s.contains('.'))) {
                s.push(if c[i] == ',' { '.' } else { c[i] });
                i += 1;
            }
            // «ПР1»: число сразу за буквами — часть имени (разбирается ниже)
            out.push(Tok::Num(s.parse().map_err(|_| format!("не число: {}", s))?));
            continue;
        }
        if ch == '[' {
            let end = c[i + 1..].iter().position(|x| *x == ']').ok_or("нет закрывающей «]»")?;
            out.push(Tok::Name(c[i + 1..i + 1 + end].iter().collect::<String>().trim().to_string()));
            i += end + 2;
            continue;
        }
        if ch.is_alphabetic() || ch == '_' {
            let mut s = String::new();
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '.' && c.get(i + 1).map(|x| x.is_alphanumeric()).unwrap_or(false)) {
                s.push(c[i]);
                i += 1;
            }
            out.push(Tok::Name(s));
            continue;
        }
        match ch {
            '(' => out.push(Tok::LParen),
            ')' => out.push(Tok::RParen),
            ';' | ',' => out.push(Tok::Sep),
            ':' => out.push(Tok::Colon),
            '+' | '-' | '*' | '/' | '^' | '%' => out.push(Tok::Op(ch.to_string())),
            '×' => out.push(Tok::Op("*".into())),
            '÷' => out.push(Tok::Op("/".into())),
            '>' | '<' | '=' | '≥' | '≤' | '≠' => {
                let two: String = c[i..(i + 2).min(c.len())].iter().collect();
                if two == ">=" || two == "<=" || two == "<>" || two == "==" || two == "!=" {
                    out.push(Tok::Op(match two.as_str() {
                        "==" => "=".into(),
                        "!=" => "<>".into(),
                        x => x.to_string(),
                    }));
                    i += 2;
                    continue;
                }
                out.push(Tok::Op(match ch {
                    '≥' => ">=".into(),
                    '≤' => "<=".into(),
                    '≠' => "<>".into(),
                    x => x.to_string(),
                }));
            }
            '!' => out.push(Tok::Op("<>".into())),
            x => return Err(format!("непонятный знак «{}»", x)),
        }
        i += 1;
    }
    Ok(out)
}

#[derive(Clone, Debug)]
enum Node {
    Num(f64),
    Name(String),
    Range(String, String),
    Neg(Box<Node>),
    Pct(Box<Node>),
    Bin(String, Box<Node>, Box<Node>),
    Call(String, Vec<Node>),
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn next(&mut self) -> Option<Tok> {
        let x = self.t.get(self.i).cloned();
        self.i += 1;
        x
    }
    fn expr(&mut self) -> Result<Node, String> {
        let l = self.add()?;
        if let Some(Tok::Op(o)) = self.peek().cloned() {
            if [">", "<", ">=", "<=", "=", "<>"].contains(&o.as_str()) {
                self.i += 1;
                let r = self.add()?;
                return Ok(Node::Bin(o, Box::new(l), Box::new(r)));
            }
        }
        Ok(l)
    }
    fn add(&mut self) -> Result<Node, String> {
        let mut l = self.mul()?;
        while let Some(Tok::Op(o)) = self.peek().cloned() {
            if o != "+" && o != "-" {
                break;
            }
            self.i += 1;
            let r = self.mul()?;
            l = Node::Bin(o, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn mul(&mut self) -> Result<Node, String> {
        let mut l = self.pow()?;
        while let Some(Tok::Op(o)) = self.peek().cloned() {
            if o != "*" && o != "/" {
                break;
            }
            self.i += 1;
            let r = self.pow()?;
            l = Node::Bin(o, Box::new(l), Box::new(r));
        }
        Ok(l)
    }
    fn pow(&mut self) -> Result<Node, String> {
        let l = self.unary()?;
        if let Some(Tok::Op(o)) = self.peek().cloned() {
            if o == "^" {
                self.i += 1;
                let r = self.pow()?;
                return Ok(Node::Bin(o, Box::new(l), Box::new(r)));
            }
        }
        Ok(l)
    }
    fn unary(&mut self) -> Result<Node, String> {
        if let Some(Tok::Op(o)) = self.peek().cloned() {
            if o == "-" || o == "+" {
                self.i += 1;
                let x = self.unary()?;
                return Ok(if o == "-" { Node::Neg(Box::new(x)) } else { x });
            }
        }
        let mut x = self.primary()?;
        while let Some(Tok::Op(o)) = self.peek() {
            if o != "%" {
                break;
            }
            self.i += 1;
            x = Node::Pct(Box::new(x));
        }
        Ok(x)
    }
    fn primary(&mut self) -> Result<Node, String> {
        match self.next() {
            Some(Tok::Num(n)) => Ok(Node::Num(n)),
            Some(Tok::LParen) => {
                let e = self.expr()?;
                match self.next() {
                    Some(Tok::RParen) => Ok(e),
                    _ => Err("не хватает закрывающей скобки «)»".into()),
                }
            }
            Some(Tok::Name(n)) => {
                if self.peek() == Some(&Tok::LParen) {
                    self.i += 1;
                    let mut args = Vec::new();
                    if self.peek() == Some(&Tok::RParen) {
                        self.i += 1;
                        return Ok(Node::Call(n, args));
                    }
                    loop {
                        args.push(self.arg()?);
                        match self.next() {
                            Some(Tok::Sep) => continue,
                            Some(Tok::RParen) => break,
                            _ => return Err(format!("в «{}(…)» не хватает «)» или «;» между значениями", n)),
                        }
                    }
                    return Ok(Node::Call(n, args));
                }
                Ok(Node::Name(n))
            }
            Some(t) => Err(format!("неожиданно: {}", tok_str(&t))),
            None => Err("формула оборвалась".into()),
        }
    }
    fn arg(&mut self) -> Result<Node, String> {
        // «ПР1:ПР5» — диапазон тем
        if let (Some(Tok::Name(a)), Some(Tok::Colon), Some(Tok::Name(b))) = (self.t.get(self.i).cloned(), self.t.get(self.i + 1).cloned(), self.t.get(self.i + 2).cloned()) {
            self.i += 3;
            return Ok(Node::Range(a, b));
        }
        self.expr()
    }
}

fn tok_str(t: &Tok) -> String {
    match t {
        Tok::Num(n) => n.to_string(),
        Tok::Name(n) => format!("«{}»", n),
        Tok::Op(o) => format!("«{}»", o),
        Tok::LParen => "«(»".into(),
        Tok::RParen => "«)»".into(),
        Tok::Sep => "«;»".into(),
        Tok::Colon => "«:»".into(),
    }
}

/// Подготовка числового подмножества OOXML для того же вычислителя, что и у журнала.
/// Прямоугольники разворачиваем по координатам, а не по порядку столбцов журнала.
pub(super) fn excel_formula(src: &str) -> Result<(Formula, Vec<String>), String> {
    use super::docview::{cell_pos, col_letters};
    if src.len() > 2048 || src.contains(['[', ']', '!', '"', '\'']) {
        return Err("ссылка или выражение вне поддерживаемого подмножества".into());
    }
    let tokens = lex(&src.replace('$', "").replace(',', ";"))?;
    if tokens.len() > 128 {
        return Err("слишком сложная формула".into());
    }
    let mut expanded = Vec::new();
    let mut refs = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if refs.len() > 8192 {
            return Err("слишком много ссылок".into());
        }
        let t = &tokens[i];
        if let Tok::Name(name) = t {
            if tokens.get(i + 1) == Some(&Tok::LParen) {
                if !matches!(
                    norm(name).as_str(),
                    "sum"
                        | "average"
                        | "min"
                        | "max"
                        | "count"
                        | "median"
                        | "abs"
                        | "if"
                        | "round"
                        | "sqrt"
                        | "power"
                        | "product"
                ) {
                    return Err(format!("функция {name} не поддерживается"));
                }
            } else if tokens.get(i + 1) == Some(&Tok::Colon) {
                let Some(Tok::Name(end)) = tokens.get(i + 2) else {
                    return Err("неверный диапазон".into());
                };
                let (x, y) = cell_pos(name).ok_or("неверное начало диапазона")?;
                let (u, v) = cell_pos(end).ok_or("неверный конец диапазона")?;
                if !matches!(
                    i.checked_sub(1).and_then(|k| tokens.get(k)),
                    Some(Tok::LParen | Tok::Sep)
                ) || !matches!(tokens.get(i + 3), Some(Tok::RParen | Tok::Sep))
                    || (x.abs_diff(u) + 1).saturating_mul(y.abs_diff(v) + 1) > 4096
                {
                    return Err("диапазон слишком велик или требует формулы массива".into());
                }
                let mut first = true;
                for row in y.min(v)..=y.max(v) {
                    for col in x.min(u)..=x.max(u) {
                        let addr = format!("{}{row}", col_letters(col));
                        if !first {
                            expanded.push(Tok::Sep);
                        }
                        first = false;
                        expanded.push(Tok::Name(addr.clone()));
                        refs.push(addr);
                    }
                }
                i += 3;
                continue;
            } else {
                cell_pos(name).ok_or("именованная ссылка не поддерживается")?;
                refs.push(name.to_ascii_uppercase());
            }
        }
        expanded.push(t.clone());
        i += 1;
    }
    let mut p = P { t: expanded, i: 0 };
    let expr = p.expr()?;
    if p.i != p.t.len() {
        return Err("не удалось разобрать формулу".into());
    }
    // Разные соглашения Excel и журнала не должны давать ложные несовпадения.
    fn validate(node: &Node, depth: usize) -> Result<(), String> {
        if depth > 20 {
            return Err("слишком глубокая формула".into());
        }
        match node {
            Node::Call(name, args) => {
                match norm(name).as_str() {
                    "power" if args.len() != 2 => {
                        return Err("неверное число аргументов POWER".into())
                    }
                    "if" if args.len() != 3 => return Err("требуются три аргумента IF".into()),
                    "abs" | "sqrt" if args.len() != 1 => {
                        return Err("требуется один аргумент".into())
                    }
                    "round" if !matches!(args.as_slice(),[_,Node::Num(n)] if n.fract()==0.0 && (0.0..=6.0).contains(n)) => {
                        return Err("поддерживается округление от 0 до 6 разрядов".into())
                    }
                    _ if args.is_empty() => return Err("нет аргументов функции".into()),
                    _ => {}
                }
                for arg in args {
                    validate(arg, depth + 1)?;
                }
            }
            Node::Bin(op, a, b) => {
                if op == "^" && matches!(b.as_ref(),Node::Bin(next,_,_) if next=="^") {
                    return Err("цепочка степеней требует явных скобок".into());
                }
                validate(a, depth + 1)?;
                validate(b, depth + 1)?;
            }
            Node::Neg(x) | Node::Pct(x) => validate(x, depth + 1)?,
            _ => {}
        }
        Ok(())
    }
    validate(&expr, 0)?;
    Ok((Formula(expr), refs))
}

/// Разобранная формула.
#[derive(Clone, Debug)]
pub struct Formula(Node);

pub fn parse(src: &str) -> Result<Formula, String> {
    let s = src.trim().trim_start_matches('=');
    if s.is_empty() {
        return Err("формула пустая".into());
    }
    let mut p = P { t: lex(s)?, i: 0 };
    let n = p.expr()?;
    if p.i < p.t.len() {
        return Err(format!("лишнее в конце: {}", tok_str(&p.t[p.i])));
    }
    Ok(Formula(n))
}

/// Значение: одно число (может быть пустым) или список (диапазон, все оценки).
enum V {
    One(Option<f64>),
    List(Vec<Option<f64>>),
}

impl V {
    fn one(self) -> Option<f64> {
        match self {
            V::One(x) => x,
            // список там, где нужно одно число, — среднее
            V::List(v) => mean(&v),
        }
    }
    fn flat(self) -> Vec<Option<f64>> {
        match self {
            V::One(x) => vec![x],
            V::List(v) => v,
        }
    }
}

fn mean(v: &[Option<f64>]) -> Option<f64> {
    let x: Vec<f64> = v.iter().flatten().copied().collect();
    if x.is_empty() { None } else { Some(x.iter().sum::<f64>() / x.len() as f64) }
}

/// Оценка 2–5 по среднему (≥4,5 → 5, ≥3,5 → 4, ≥2,5 → 3, иначе 2).
pub fn grade_of(x: f64) -> f64 {
    to_grade(x, 4.5, 3.5, 2.5)
}

/// Оценка 2–5 по среднему: ≥4,5 → 5, ≥3,5 → 4, ≥2,5 → 3, иначе 2 (пороги можно задать).
fn to_grade(x: f64, t5: f64, t4: f64, t3: f64) -> f64 {
    if x >= t5 - 1e-9 {
        5.0
    } else if x >= t4 - 1e-9 {
        4.0
    } else if x >= t3 - 1e-9 {
        3.0
    } else {
        2.0
    }
}

fn eval(n: &Node, cx: &Ctx) -> Result<V, String> {
    Ok(match n {
        Node::Num(x) => V::One(Some(*x)),
        Node::Name(name) => {
            let k = norm(name);
            let list = |kind: Option<&str>| V::List(cx.topics.iter().filter(|(_, _, kd)| kd != "custom" && kind.map(|k| k == kd).unwrap_or(true)).map(|(_, v, _)| *v).collect());
            match k.as_str() {
                "все_оценки" | "оценки" => list(None),
                "оценки_работ" => list(Some("work")),
                "оценки_тестов" => list(Some("test")),
                "оценки_итоговой" => list(Some("exam")),
                _ => {
                    if let Some((_, v, _)) = cx.topics.iter().find(|(c, _, _)| norm(c) == k) {
                        V::One(*v)
                    } else if let Some(v) = cx.names.get(&k) {
                        V::One(*v)
                    } else {
                        return Err(format!("не знаю «{}»: это не тема журнала, не свой средний и не встроенное имя", name));
                    }
                }
            }
        }
        Node::Range(a, b) => {
            let pos = |x: &str| cx.topics.iter().position(|(c, _, _)| norm(c) == norm(x));
            let (Some(i), Some(j)) = (pos(a), pos(b)) else { return Err(format!("диапазон «{}:{}»: нет такой темы", a, b)) };
            let (i, j) = if i <= j { (i, j) } else { (j, i) };
            V::List(cx.topics[i..=j].iter().filter(|(_, _, k)| k != "custom").map(|(_, v, _)| *v).collect())
        }
        Node::Neg(x) => V::One(eval(x, cx)?.one().map(|v| -v)),
        Node::Pct(x) => V::One(eval(x, cx)?.one().map(|v| v / 100.0)),
        Node::Bin(op, a, b) => {
            let (x, y) = (eval(a, cx)?.one(), eval(b, cx)?.one());
            let (Some(x), Some(y)) = (x, y) else {
                // сравнение с пустым: пусто = 0 только для «=»/«<>» не делаем — просто пусто
                return Ok(V::One(None));
            };
            V::One(match op.as_str() {
                "+" => Some(x + y),
                "-" => Some(x - y),
                "*" => Some(x * y),
                "/" => {
                    if y == 0.0 {
                        None
                    } else {
                        Some(x / y)
                    }
                }
                "^" => Some(x.powf(y)),
                ">" => Some((x > y) as i32 as f64),
                "<" => Some((x < y) as i32 as f64),
                ">=" => Some((x >= y - 1e-9) as i32 as f64),
                "<=" => Some((x <= y + 1e-9) as i32 as f64),
                "=" => Some(((x - y).abs() < 1e-9) as i32 as f64),
                "<>" => Some(((x - y).abs() >= 1e-9) as i32 as f64),
                _ => return Err(format!("непонятная операция «{}»", op)),
            })
        }
        Node::Call(f, args) => {
            let fname = norm(f);
            let all = |args: &[Node]| -> Result<Vec<Option<f64>>, String> {
                let mut v = Vec::new();
                for a in args {
                    v.extend(eval(a, cx)?.flat());
                }
                Ok(v)
            };
            let nums = |args: &[Node]| -> Result<Vec<f64>, String> { Ok(all(args)?.into_iter().flatten().collect()) };
            let argn = |k: usize| -> Result<Option<f64>, String> {
                match args.get(k) {
                    Some(a) => Ok(eval(a, cx)?.one()),
                    None => Ok(None),
                }
            };
            // ии(ПР1:ПР5), списано(тест1; ПР2), нарушения(…) — по выбранным темам
            let viol_count = |want: &str| -> Result<f64, String> {
                let mut codes: Vec<String> = Vec::new();
                for a in args {
                    match a {
                        Node::Name(n) => codes.push(norm(n)),
                        Node::Range(a, b) => {
                            let pos = |x: &str| cx.topics.iter().position(|(c, _, _)| norm(c) == norm(x));
                            let (Some(i), Some(j)) = (pos(a), pos(b)) else { return Err(format!("диапазон «{}:{}»: нет такой темы", a, b)) };
                            let (i, j) = if i <= j { (i, j) } else { (j, i) };
                            codes.extend(cx.topics[i..=j].iter().map(|(c, _, _)| norm(c)));
                        }
                        _ => return Err(format!("{}(…): укажите темы или диапазон, например {}(ПР1:ПР5)", f, f)),
                    }
                }
                Ok(cx.viol.iter().filter(|(c, v)| (args.is_empty() || codes.contains(c)) && (want.is_empty() || v.as_str() == want)).count() as f64)
            };
            match fname.as_str() {
                "ии" | "ai" => V::One(Some(viol_count("ai")?)),
                "списано" | "списывание" => V::One(Some(viol_count("plagiarism")?)),
                "нарушения" | "нарушений" => V::One(Some(viol_count("")?)),
                "сред" | "среднее" | "срзнач" | "avg" | "average" => V::One(mean(&all(args)?)),
                "сумма" | "сумм" | "sum" => {
                    let v = nums(args)?;
                    V::One(if v.is_empty() { None } else { Some(v.iter().sum()) })
                }
                "мин" | "min" => V::One(nums(args)?.into_iter().reduce(f64::min)),
                "макс" | "max" => V::One(nums(args)?.into_iter().reduce(f64::max)),
                "кол" | "количество" | "счет" | "count" => V::One(Some(nums(args)?.len() as f64)),
                "пустых" | "несдано" => V::One(Some(all(args)?.iter().filter(|x| x.is_none()).count() as f64)),
                "сколько" | "счетесли" | "countif" => {
                    // сколько(значение; список…): сколько раз встречается оценка
                    let want = argn(0)?.ok_or("сколько(оценка; где): первым укажите оценку, например сколько(5; все_оценки)")?;
                    V::One(Some(all(&args[1..])?.iter().flatten().filter(|x| (**x - want).abs() < 1e-9).count() as f64))
                }
                "медиана" | "median" => {
                    let mut v = nums(args)?;
                    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                    V::One(if v.is_empty() { None } else if v.len() % 2 == 1 { Some(v[v.len() / 2]) } else { Some((v[v.len() / 2 - 1] + v[v.len() / 2]) / 2.0) })
                }
                "округл" | "округлить" | "round" => {
                    let d = argn(1)?.unwrap_or(0.0).clamp(0.0, 6.0) as i32;
                    let k = 10f64.powi(d);
                    V::One(argn(0)?.map(|x| (x * k + 1e-9 * x.signum()).round() / k))
                }
                "вверх" | "ceil" => V::One(argn(0)?.map(f64::ceil)),
                "вниз" | "floor" => V::One(argn(0)?.map(f64::floor)),
                "sqrt" | "корень" => V::One(argn(0)?.filter(|x| *x >= 0.0).map(f64::sqrt)),
                "product" | "произвед" => V::One(Some(nums(args)?.into_iter().product())),
                "power" | "степень" => V::One(argn(0)?.zip(argn(1)?).map(|(x,y)| x.powf(y))),
                "модуль" | "abs" => V::One(argn(0)?.map(f64::abs)),
                "оценка" | "grade" => {
                    let t5 = argn(1)?.unwrap_or(4.5);
                    let t4 = argn(2)?.unwrap_or(3.5);
                    let t3 = argn(3)?.unwrap_or(2.5);
                    V::One(argn(0)?.map(|x| to_grade(x, t5, t4, t3)))
                }
                "процент" | "percent" => {
                    let (a, b) = (argn(0)?, argn(1)?);
                    V::One(match (a, b) {
                        (Some(a), Some(b)) if b != 0.0 => Some(a / b * 100.0),
                        _ => None,
                    })
                }
                "если" | "if" => {
                    if args.len() < 2 {
                        return Err("если(условие; тогда; иначе)".into());
                    }
                    let c = argn(0)?;
                    match c {
                        Some(c) if c != 0.0 => V::One(argn(1)?),
                        Some(_) => V::One(argn(2)?),
                        None => V::One(None),
                    }
                }
                "и" | "and" => V::One(Some(args.iter().map(|a| eval(a, cx).map(|v| v.one().map(|x| x != 0.0).unwrap_or(false))).collect::<Result<Vec<_>, _>>()?.into_iter().all(|x| x) as i32 as f64)),
                "или" | "or" => V::One(Some(args.iter().map(|a| eval(a, cx).map(|v| v.one().map(|x| x != 0.0).unwrap_or(false))).collect::<Result<Vec<_>, _>>()?.into_iter().any(|x| x) as i32 as f64)),
                "пусто" | "isblank" => V::One(Some(argn(0)?.is_none() as i32 as f64)),
                "или0" | "ifblank" => V::One(Some(argn(0)?.unwrap_or(argn(1)?.unwrap_or(0.0)))),
                _ => return Err(format!("не знаю функцию «{}»", f)),
            }
        }
    })
}

/// Round once in the precision saved for the actual journal column.
pub fn column_value(x: f64, digits: i64) -> f64 {
    if digits < 0 { return grade_of(x); }
    let p = 10f64.powi(digits.clamp(0, 4) as i32);
    (x * p + 1e-9 * x.signum()).round() / p
}

impl Formula {
    /// An attestation formula must not silently count a missing/out-of-period
    /// topic as zero (including inside lazy branches or violation counters).
    pub(super) fn check_score_scope(&self, cx: &Ctx) -> Result<(), String> {
        fn check(node: &Node, cx: &Ctx) -> Result<(), String> {
            let topic = |s: &str| cx.topics.iter().any(|(c, _, _)| norm(c) == norm(s));
            let bad = |s: &str| format!("«{}» недоступно для автомата в этом предмете и периоде", s);
            match node {
                Node::Num(_) => Ok(()),
                Node::Name(n) => {
                    let k = norm(n);
                    if matches!(k.as_str(), "все_оценки" | "оценки" | "оценки_работ" | "оценки_тестов")
                        || topic(n) || cx.names.contains_key(&k) { Ok(()) } else { Err(bad(n)) }
                }
                Node::Range(a,b) => if !topic(a) { Err(bad(a)) } else if !topic(b) { Err(bad(b)) } else { Ok(()) },
                Node::Neg(x) | Node::Pct(x) => check(x,cx),
                Node::Bin(_,a,b) => { check(a,cx)?; check(b,cx) }
                Node::Call(f,args) => {
                    let counter = matches!(norm(f).as_str(), "ии" | "ai" | "списано" | "списывание" | "plagiarism" | "нарушения" | "нарушений");
                    for a in args {
                        if counter {
                            if let Node::Name(n) = a { if !topic(n) { return Err(bad(n)); } }
                        }
                        check(a,cx)?;
                    }
                    Ok(())
                }
            }
        }
        check(&self.0,cx)
    }
    pub fn eval(&self, cx: &Ctx) -> Result<Option<f64>, String> {
        Ok(eval(&self.0, cx)?.one().filter(|x| x.is_finite()))
    }
}

/// Вычислить: формула → значение с нужной точностью (`digits` < 0 — оценкой 2–5).
#[cfg(test)]
fn run(src: &str, cx: &Ctx, digits: i64) -> Result<Option<f64>, String> {
    let f = parse(src)?;
    Ok(f.eval(cx)?.map(|x| {
        if digits < 0 {
            to_grade(x, 4.5, 3.5, 2.5)
        } else {
            let k = 10f64.powi(digits.min(4) as i32);
            (x * k + 1e-9 * x.signum()).round() / k
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx<'a>(t: &'a [(String, Option<f64>, String)]) -> Ctx<'a> {
        let mut names = HashMap::new();
        names.insert("работы".into(), Some(4.0));
        names.insert("тесты".into(), Some(3.0));
        names.insert("все".into(), Some(3.75));
        names.insert("долги".into(), Some(1.0));
        names.insert("модуль 1".into(), Some(4.5));
        Ctx { topics: t, names, viol: HashMap::new() }
    }

    #[test]
    fn formulas() {
        let t: Vec<(String, Option<f64>, String)> = vec![
            ("ПР1".into(), Some(5.0), "work".into()),
            ("ПР2".into(), Some(3.0), "work".into()),
            ("ПР3".into(), None, "work".into()),
            ("Тест 1".into(), Some(3.0), "test".into()),
            ("Пропуски".into(), Some(2.0), "custom".into()),
        ];
        let mut c = cx(&t);
        c.viol.insert("пр2".into(), "ai".into());
        c.viol.insert("тест 1".into(), "plagiarism".into());
        let r = |s: &str| run(s, &c, 2).unwrap();
        assert_eq!(r("сред(работы; тесты)"), Some(3.5));
        assert_eq!(r("ии()"), Some(1.0));
        assert_eq!(r("списано()"), Some(1.0));
        assert_eq!(r("нарушения()"), Some(2.0));
        assert_eq!(r("нарушения(ПР1:ПР3)"), Some(1.0));
        assert_eq!(r("ии(ПР1:ПР3) + списано([Тест 1])"), Some(2.0));
        assert_eq!(r("0,6*работы + 0,4*тесты"), Some(3.6));
        assert_eq!(r("=(работы+тесты)/2"), Some(3.5));
        assert_eq!(r("сумма(ПР1:ПР3)"), Some(8.0));
        assert_eq!(r("сред(ПР1:ПР3)"), Some(4.0));
        assert_eq!(r("кол(все_оценки)"), Some(3.0));
        assert_eq!(r("сколько(3; все_оценки)"), Some(2.0));
        assert_eq!(r("пустых(ПР1:ПР3)"), Some(1.0));
        assert_eq!(r("[Тест 1] + 1"), Some(4.0));
        assert_eq!(r("[модуль 1]"), Some(4.5));
        assert_eq!(r("оценка(все)"), Some(4.0));
        assert_eq!(r("оценка(4,4)"), Some(4.0));
        assert_eq!(r("если(долги > 0; 2; оценка(все))"), Some(2.0));
        assert_eq!(r("ПР3 + 1"), None);
        assert_eq!(r("процент(2; 3)"), Some(66.67));
        assert_eq!(r("макс(ПР1; ПР2; ПР3)"), Some(5.0));
        assert_eq!(r("пропуски * 2"), Some(4.0));
        assert_eq!(run("все", &c, -1).unwrap(), Some(4.0));
        assert!(run("сред(работы; ", &c, 2).is_err());
        assert!(run("ПР9 + 1", &c, 2).unwrap_err().contains("ПР9"));
        assert!(run("бла(1)", &c, 2).is_err());
    }
}
