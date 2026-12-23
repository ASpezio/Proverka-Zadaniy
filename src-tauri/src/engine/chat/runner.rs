use super::super::llm::{ChatResult, LlmError, ToolCall, ToolDef};
use super::*;

fn tools() -> Vec<ToolDef> {
    let obj = Json::obj()
        .with("type", "object")
        .with("additionalProperties", false);
    vec![
        ToolDef {
            name: "search_works".into(),
            description: "Поиск по уже выбранным работам и разрешённым источникам".into(),
            schema: obj.clone().with(
                "properties",
                Json::obj().with("query", Json::obj().with("type", "string")),
            ),
        },
        ToolDef {
            name: "list_sources".into(),
            description: "Перечень уже разрешённых преподавателем источников".into(),
            schema: obj.clone(),
        },
        ToolDef {
            name: "read_source".into(),
            description: "Прочитать только уже разрешённый источник по S-идентификатору".into(),
            schema: obj
                .with(
                    "properties",
                    Json::obj().with("id", Json::obj().with("type", "string")),
                )
                .with("required", vec!["id".to_string()]),
        },
    ]
}
fn execute(c: &ToolCall, sources: &[context::Source]) -> String {
    match c.name.as_str() {
        "search_works" => {
            let query = c.args.get("query").str_or("").to_lowercase();
            Json::Arr(
                sources
                    .iter()
                    .filter(|s| s.label.to_lowercase().contains(&query))
                    .map(|s| {
                        Json::obj()
                            .with("id", &s.id)
                            .with("label", &s.label)
                            .with("kind", &s.kind)
                    })
                    .collect(),
            )
            .to_string()
        }
        "list_sources" => Json::Arr(
            sources
                .iter()
                .map(|s| Json::obj().with("id", &s.id).with("label", &s.label))
                .collect(),
        )
        .to_string(),
        "read_source" => {
            let id = c.args.get("id").str_or("");
            sources
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.text.clone())
                .unwrap_or("Нет такого разрешённого источника".into())
        }
        _ => "Инструмент не разрешён. Изменения возможны только через подтверждение.".into(),
    }
}
fn update(rid: &str, body: &str) {
    if let Some(r) = state().runs.get_mut(rid) {
        if !r.cancel.load(Ordering::Acquire) && r.status.get("status").as_str() == Some("running") {
            r.status.set("body", body);
        }
    }
}
fn active(core: &Core, plan: &Plan, cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Остановлено".into());
    }
    check(core)?;
    let p = grader::active_provider(core).ok_or("Модель больше не выбрана")?;
    if provider_route(&p) != plan.route {
        return Err("Модель изменилась во время диалога".into());
    }
    if core.running.load(Ordering::Acquire) || grader::TRIAL.load(Ordering::Acquire) {
        return Err("Модель занята проверкой".into());
    }
    Ok(())
}
fn answer(
    core: &Arc<Core>,
    rid: &str,
    plan: &Plan,
    cancel: &AtomicBool,
) -> Result<(String, Json), String> {
    let mut msgs = plan.msgs.clone();
    let mut counts_in = 0i64;
    let mut counts_out = 0i64;
    let mut unknown = false;
    let mut calls = 0usize;
    for round in 0..3 {
        active(core, plan, cancel)?;
        let defs = if round < 2 { tools() } else { vec![] };
        let transport = core.http.as_ref();
        let delta = |body: &str| {
            if check(core).is_ok() {
                update(rid, body)
            }
        };
        let response = if transport.supports_stream() {
            stream(transport, &plan.provider, &msgs, &defs, cancel, &delta)
        } else {
            // The devserver and providers lacking streaming may use a complete response.
            llm::chat_dialog_once(transport, &plan.provider, &msgs, &defs, cancel)
                .or_else(|e| {
                    if round == 0 && matches!(e, LlmError::ToolsUnsupported(_)) {
                        llm::chat_dialog_once(transport, &plan.provider, &msgs, &[], cancel)
                    } else {
                        Err(e)
                    }
                })
                .map_err(|_| {
                    "Сервер модели не смог ответить. Проверьте адрес, доступность и контекст."
                        .to_string()
                })
        }?;
        active(core, plan, cancel)?;
        update(rid, &response.content);
        counts_in = counts_in.saturating_add(response.tokens_in.max(0));
        counts_out = counts_out.saturating_add(response.tokens_out.max(0));
        unknown |= response.tokens_in <= 0 || response.tokens_out <= 0;
        if response.content.chars().count() > 100_000 {
            return Err("Ответ модели превышает допустимый размер".into());
        }
        if response.tool_calls.is_empty() || round == 2 {
            let mut answer = response.content;
            if response.truncated {
                answer.push_str("\n\n[Ответ остановлен по лимиту модели.]")
            }
            return Ok((
                answer,
                Json::obj()
                    .with(
                        "tokens_in",
                        if unknown && counts_in == 0 {
                            None
                        } else {
                            Some(counts_in)
                        },
                    )
                    .with(
                        "tokens_out",
                        if unknown && counts_out == 0 {
                            None
                        } else {
                            Some(counts_out)
                        },
                    )
                    .with("unknown", unknown),
            ));
        }
        let tc = response.tool_calls;
        calls += tc.len();
        if calls > 6 {
            return Err("Превышен лимит обращений к источникам.".into());
        }
        msgs.push(Msg::Assistant {
            content: response.content,
            tool_calls: tc.clone(),
        });
        let mut bytes = 0;
        for call in &tc {
            // These are already in the approved context; no model-directed reads from disk or journal.
            let mut text = execute(call, &plan.sources);
            text = text.chars().take(2000).collect();
            bytes += text.len();
            msgs.push(Msg::Tool {
                call_id: call.id.clone(),
                name: call.name.clone(),
                content: text,
            });
        }
        let (budget, _) = grader::budget(&plan.provider);
        let chars = msgs
            .iter()
            .map(|m| match m {
                Msg::System(t) | Msg::User(t) => t.chars().count(),
                Msg::UserImages { text, .. } => text.chars().count(),
                Msg::Assistant {
                    content,
                    tool_calls,
                } => {
                    content.chars().count()
                        + tool_calls
                            .iter()
                            .map(|c| c.args.to_string().chars().count())
                            .sum::<usize>()
                }
                Msg::Tool { content, .. } => content.chars().count(),
            })
            .sum::<usize>();
        if bytes > 20000 || chars > budget {
            return Err("Для дальнейшего разбора источников не хватает контекста модели.".into());
        }
    }
    Err("Не удалось завершить разбор".into())
}
pub(super) fn run(core: Arc<Core>, rid: String, plan: Plan, cancel: Arc<AtomicBool>) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        answer(&core, &rid, &plan, &cancel)
    }))
    .unwrap_or_else(|_| Err("Внутренняя ошибка генерации".into()));
    let mut s = state();
    let Some(r) = s.runs.get_mut(&rid) else {
        return;
    };
    r.active = false;
    if r.cancel.load(Ordering::Acquire) || r.status.get("status").as_str() != Some("running") {
        return;
    }
    if check(&core).is_err() {
        r.status = Json::obj().with("status", "cancelled");
        return;
    }
    match result {
        Ok((mut body, usage)) => {
            // A stale archive/deleted thread never receives a late result.
            if store::get(&core, &plan.thread).map_or(true, |t| {
                t.get("archived").bool_or(false) || t.get("detached").bool_or(false)
            }) {
                r.status = Json::obj().with("status", "cancelled");
                return;
            }
            let proposals = if body.ends_with("[Ответ остановлен по лимиту модели.]")
            {
                vec![]
            } else {
                actions::proposals(&core, &mut body, &plan.targets, &plan.thread)
            };
            let citations = context::verify_citations(&body, &plan.sources);
            let message = Json::obj()
                .with("id", id().unwrap_or_else(|_| rid.clone()))
                .with("role", "assistant")
                .with("body", &body)
                .with("status", "done")
                .with("usage", usage.clone())
                .with("external_safe", plan.off_device)
                .with("send_scope", &plan.consent_scope)
                .with(
                    "transfer_targets",
                    plan.targets
                        .iter()
                        .map(|t| {
                            Json::obj()
                                .with("work", &t.id)
                                .with("revision", &t.revision)
                        })
                        .collect::<Vec<_>>(),
                )
                .with("citations", citations.clone())
                .with("proposals", proposals.clone())
                .with("created_at", core::now_s());
            match store::append(&core, &plan.thread, message) {
                Ok(()) => {
                    r.status = Json::obj()
                        .with("status", "done")
                        .with("body", body)
                        .with("usage", usage)
                        .with("citations", citations)
                        .with("proposals", proposals)
                }
                Err(_) => {
                    r.status = Json::obj()
                        .with("status", "error")
                        .with("error", "Диалог изменился или не удалось сохранить ответ.")
                        .with("body", "")
                }
            }
        }
        Err(e) => {
            let body = r.status.get("body").str_or("");
            let usage = Json::obj().with("unknown", true);
            let _ = store::append(
                &core,
                &plan.thread,
                Json::obj()
                    .with("id", id().unwrap_or_else(|_| rid.clone()))
                    .with("role", "assistant")
                    .with("body", &body)
                    .with("status", "error")
                    .with("error", &e)
                    .with("usage", usage.clone()),
            );
            r.status = Json::obj()
                .with("status", "error")
                .with("error", e)
                .with("body", body)
                .with("usage", usage);
        }
    }
}

// Read real SSE/NDJSON, not simulated typing. Bound incomplete frame buffers and total answer.
#[derive(Default)]
struct Decode {
    buf: Vec<u8>,
    whole: String,
    total: usize,
    content: String,
    done: bool,
    truncated: bool,
    tokens_in: i64,
    tokens_out: i64,
    calls: std::collections::BTreeMap<usize, (String, String, String)>,
}
impl Decode {
    fn packet(&mut self, raw: &str, kind: &str) -> Result<(), String> {
        if raw == "[DONE]" {
            self.done = true;
            return Ok(());
        }
        let j = json::parse(raw).map_err(|_| "Некорректное событие потока".to_string())?;
        if !j.get("error").is_null() {
            return Err("Модель сообщила об ошибке".into());
        }
        match kind {
            "ollama" => {
                let m = j.get("message");
                self.content
                    .push_str(m.get("content").as_str().unwrap_or(""));
                for (i, c) in m.get("tool_calls").as_arr().iter().enumerate() {
                    let f = c.get("function");
                    self.calls.insert(
                        i,
                        (
                            format!("call_{i}"),
                            f.get("name").str_or(""),
                            f.get("arguments").to_string(),
                        ),
                    );
                }
                if j.get("done").bool_or(false) {
                    self.done = true;
                    self.truncated = j.get("done_reason").as_str() == Some("length");
                    self.tokens_in = j.get("prompt_eval_count").i64_or(0);
                    self.tokens_out = j.get("eval_count").i64_or(0);
                }
            }
            "anthropic" => {
                let ix = j.get("index").i64_or(0).max(0) as usize;
                match j.get("type").as_str() {
                    Some("message_start") => {
                        self.tokens_in = j.get("message").get("usage").get("input_tokens").i64_or(0)
                    }
                    Some("content_block_start") => {
                        let b = j.get("content_block");
                        if b.get("type").as_str() == Some("tool_use") {
                            self.calls.insert(
                                ix,
                                (
                                    b.get("id").str_or(""),
                                    b.get("name").str_or(""),
                                    String::new(),
                                ),
                            );
                        } else if b.get("type").as_str() == Some("text") {
                            self.content.push_str(b.get("text").as_str().unwrap_or(""));
                        }
                    }
                    Some("content_block_delta") => {
                        let d = j.get("delta");
                        if d.get("type").as_str() == Some("text_delta") {
                            self.content.push_str(d.get("text").as_str().unwrap_or(""));
                        } else if d.get("type").as_str() == Some("input_json_delta") {
                            if let Some(c) = self.calls.get_mut(&ix) {
                                c.2.push_str(d.get("partial_json").as_str().unwrap_or(""));
                            }
                        }
                    }
                    Some("message_delta") => {
                        self.tokens_out = j.get("usage").get("output_tokens").i64_or(0);
                        self.truncated =
                            j.get("delta").get("stop_reason").as_str() == Some("max_tokens");
                    }
                    Some("message_stop") => self.done = true,
                    _ => {}
                }
            }
            _ => {
                let ch = j.get("choices").idx(0);
                let d = if ch.get("delta").is_null() {
                    ch.get("message")
                } else {
                    ch.get("delta")
                };
                self.content
                    .push_str(d.get("content").as_str().unwrap_or(""));
                for (i, c) in d.get("tool_calls").as_arr().iter().enumerate() {
                    let ix = c.get("index").i64_or(i as i64);
                    if !(0..8).contains(&ix) {
                        return Err("Слишком много вызовов".into());
                    }
                    let slot = self.calls.entry(ix as usize).or_default();
                    slot.0.push_str(c.get("id").as_str().unwrap_or(""));
                    slot.1
                        .push_str(c.get("function").get("name").as_str().unwrap_or(""));
                    slot.2
                        .push_str(c.get("function").get("arguments").as_str().unwrap_or(""));
                }
                let finish = ch.get("finish_reason").as_str().unwrap_or("");
                if !finish.is_empty() {
                    self.done = true;
                    self.truncated = matches!(finish, "length" | "max_tokens");
                }
                if !j.get("usage").is_null() {
                    self.tokens_in = j.get("usage").get("prompt_tokens").i64_or(0);
                    self.tokens_out = j.get("usage").get("completion_tokens").i64_or(0);
                }
            }
        }
        if self.content.len() > 400_000
            || self.calls.len() > 8
            || self.calls.values().any(|c| c.2.len() > 20000)
        {
            return Err("Поток превышает предел".into());
        }
        Ok(())
    }
    fn feed(&mut self, b: &[u8], kind: &str, cb: &dyn Fn(&str)) -> Result<(), String> {
        self.total += b.len();
        if self.total > 8 * 1024 * 1024 {
            return Err("Слишком большой поток ответа".into());
        }
        self.buf.extend_from_slice(b);
        while let Some(n) = self.buf.iter().position(|c| *c == b'\n') {
            let line = self.buf.drain(..=n).collect::<Vec<_>>();
            let text = std::str::from_utf8(&line)
                .map_err(|_| "Некорректный UTF-8 в потоке")?
                .trim();
            let raw = if kind == "ollama" {
                Some(text)
            } else {
                text.strip_prefix("data:").map(str::trim)
            };
            if let Some(raw) = raw.filter(|x| !x.is_empty()) {
                self.packet(raw, kind)?;
                cb(&self.content);
            } else if kind != "ollama"
                && (text.starts_with('{') || !self.whole.is_empty())
                && !text.starts_with("event:")
                && !text.starts_with(':')
            {
                self.whole.push_str(text);
                self.whole.push('\n');
            }
        }
        if self.buf.len() > 500_000 {
            return Err("Слишком большой блок потока".into());
        }
        Ok(())
    }
}
fn streaming_body(p: &Provider, msgs: &[Msg], defs: &[ToolDef]) -> (String, Json) {
    let kind = p.kind.as_str();
    let mut system = String::new();
    let mut rows = vec![];
    for m in msgs {
        match m {
            Msg::System(t) if kind == "anthropic" => system.push_str(t),
            Msg::System(t) => rows.push(Json::obj().with("role", "system").with(
                "content",
                if p.no_think {
                    format!("{t}\n/no_think")
                } else {
                    t.clone()
                },
            )),
            Msg::User(t) => rows.push(Json::obj().with("role", "user").with("content", t)),
            Msg::UserImages { text, images } => {
                let mut blocks = vec![Json::obj().with("type", "text").with("text", text)];
                if kind == "ollama" {
                    rows.push(Json::obj().with("role", "user").with("content", text).with(
                        "images",
                        images.iter().map(|(_, b)| b.clone()).collect::<Vec<_>>(),
                    ));
                } else {
                    for (mime, b64) in images {
                        blocks.push(if kind == "anthropic" {
                            Json::obj().with("type", "image").with(
                                "source",
                                Json::obj()
                                    .with("type", "base64")
                                    .with("media_type", mime)
                                    .with("data", b64),
                            )
                        } else {
                            Json::obj().with("type", "image_url").with(
                                "image_url",
                                Json::obj().with("url", format!("data:{mime};base64,{b64}")),
                            )
                        });
                    }
                    rows.push(Json::obj().with("role", "user").with("content", blocks));
                }
            }
            Msg::Assistant {
                content,
                tool_calls,
            } => {
                if kind == "anthropic" {
                    let mut a = vec![Json::obj().with("type", "text").with("text", content)];
                    for c in tool_calls {
                        a.push(
                            Json::obj()
                                .with("type", "tool_use")
                                .with("id", &c.id)
                                .with("name", &c.name)
                                .with("input", c.args.clone()),
                        )
                    }
                    rows.push(Json::obj().with("role", "assistant").with("content", a));
                } else {
                    let mut r = Json::obj()
                        .with("role", "assistant")
                        .with("content", content);
                    if !tool_calls.is_empty() {
                        let a = tool_calls
                            .iter()
                            .map(|c| {
                                if kind == "ollama" {
                                    Json::obj().with(
                                        "function",
                                        Json::obj()
                                            .with("name", &c.name)
                                            .with("arguments", c.args.clone()),
                                    )
                                } else {
                                    Json::obj().with("id", &c.id).with("type", "function").with(
                                        "function",
                                        Json::obj()
                                            .with("name", &c.name)
                                            .with("arguments", c.args.to_string()),
                                    )
                                }
                            })
                            .collect::<Vec<_>>();
                        r.set("tool_calls", a);
                    }
                    rows.push(r);
                }
            }
            Msg::Tool {
                call_id,
                name,
                content,
            } => {
                if kind == "anthropic" {
                    rows.push(
                        Json::obj().with("role", "user").with(
                            "content",
                            vec![Json::obj()
                                .with("type", "tool_result")
                                .with("tool_use_id", call_id)
                                .with("content", content)],
                        ),
                    );
                } else if kind == "ollama" {
                    rows.push(
                        Json::obj()
                            .with("role", "tool")
                            .with("tool_name", name)
                            .with("content", content),
                    );
                } else {
                    rows.push(
                        Json::obj()
                            .with("role", "tool")
                            .with("tool_call_id", call_id)
                            .with("content", content),
                    );
                }
            }
        }
    }
    let mut body = Json::obj()
        .with("model", &p.model)
        .with("messages", rows)
        .with("stream", true);
    let url = if kind == "ollama" {
        body.set(
            "options",
            Json::obj()
                .with("num_ctx", p.num_ctx)
                .with("num_predict", p.max_tokens)
                .with("temperature", p.temperature),
        );
        body.set("think", !p.no_think);
        format!("{}/api/chat", p.base_url)
    } else if kind == "anthropic" {
        body.set("max_tokens", p.max_tokens);
        body.set("system", system);
        format!("{}/v1/messages", p.base_url.trim_end_matches("/v1"))
    } else {
        body.set("max_tokens", p.max_tokens);
        body.set("temperature", p.temperature);
        body.set("stream_options", Json::obj().with("include_usage", true));
        format!("{}/chat/completions", p.base_url)
    };
    if !defs.is_empty() {
        body.set(
            "tools",
            defs.iter()
                .map(|d| {
                    if kind == "anthropic" {
                        Json::obj()
                            .with("name", &d.name)
                            .with("description", &d.description)
                            .with("input_schema", d.schema.clone())
                    } else {
                        Json::obj().with("type", "function").with(
                            "function",
                            Json::obj()
                                .with("name", &d.name)
                                .with("description", &d.description)
                                .with("parameters", d.schema.clone()),
                        )
                    }
                })
                .collect::<Vec<_>>(),
        );
    }
    (url, body)
}
fn stream(
    http: &dyn super::super::http::HttpClient,
    p: &Provider,
    msgs: &[Msg],
    defs: &[ToolDef],
    cancel: &AtomicBool,
    cb: &dyn Fn(&str),
) -> Result<ChatResult, String> {
    let (url, body) = streaming_body(p, msgs, defs);
    let mut dec = Decode::default();
    let status = http.request_stream(
        "POST",
        &url,
        &p.headers(),
        Some(&body.to_string()),
        p.timeout_s,
        cancel,
        &mut |b| dec.feed(b, &p.kind, cb),
    );
    // Only fallback on explicit compatibility HTTP errors, before any text/event; never re-send partial response.
    if matches!(status, Ok(400 | 404 | 415 | 422 | 501))
        && dec.total == 0
        && !cancel.load(Ordering::Acquire)
    {
        return llm::chat_dialog_once(http, p, msgs, &[], cancel)
            .map_err(|_| "Непотоковый запрос также не выполнен".into());
    }
    if status.map_or(true, |s| !(200..300).contains(&s)) {
        return Err("Потоковый запрос не выполнен. Проверьте модель и сервер.".into());
    }
    if !dec.buf.is_empty() {
        let rest = std::mem::take(&mut dec.buf);
        dec.feed(&rest, &p.kind, cb)?;
        dec.feed(b"\n", &p.kind, cb)?;
    }
    if !dec.done && !dec.whole.trim().is_empty() {
        let raw = std::mem::take(&mut dec.whole);
        dec.packet(raw.trim(), &p.kind)?;
        cb(&dec.content);
    }
    if !dec.done {
        return Err("Поток оборвался до завершения ответа".into());
    }
    let mut result = ChatResult {
        content: dec.content,
        truncated: dec.truncated,
        tokens_in: dec.tokens_in,
        tokens_out: dec.tokens_out,
        ..Default::default()
    };
    for (_, (id, name, args)) in dec.calls {
        let args = if args.trim().is_empty() {
            Json::obj()
        } else {
            json::parse(&args).map_err(|_| "Аргументы инструмента недопустимы")?
        };
        result.tool_calls.push(ToolCall { id, name, args });
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sse_split_utf8_and_usage() {
        let data="data: {\"choices\":[{\"delta\":{\"content\":\"Привет\"},\"finish_reason\":null}]}\n\ndata: {\"choices\":[{\"finish_reason\":\"stop\"}]}\n\ndata: {\"usage\":{\"prompt_tokens\":22,\"completion_tokens\":3}}\n\ndata: [DONE]\n\n";
        let mut d = Decode::default();
        for b in data.as_bytes() {
            d.feed(&[*b], "openai", &|_| {}).unwrap()
        }
        assert_eq!(d.content, "Привет");
        assert!(d.done);
        assert_eq!(d.tokens_in, 22);
        assert_eq!(d.tokens_out, 3);
    }
    #[test]
    fn source_tool_can_only_read_frozen_sources() {
        let t = ToolCall {
            id: "1".into(),
            name: "submit_grade".into(),
            args: Json::obj(),
        };
        assert!(execute(&t, &[]).contains("не разрешён"))
    }
}
