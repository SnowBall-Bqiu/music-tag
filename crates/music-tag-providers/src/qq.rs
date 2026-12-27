//! QQ's public suggestions are independent of the full catalogue search.
//! Keep suggestions labelled, never promote an album/artist MID to a track,
//! and do not retry a denied search or replay a metadata POST.
use super::*;

const SUGGEST: &str = "https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg";
const SUGGEST_LIMIT: usize = 4;
const SUGGEST_NOTICE: &str = "QQ 音乐公开联想候选，结果数量有限。";

fn section(kind: &str) -> Result<(&'static str, u8), String> {
    match kind {
        "song" => Ok(("song", 0)),
        "artist" => Ok(("singer", 1)),
        "album" => Ok(("album", 2)),
        _ => Err("不支持的 QQ 音乐检索类型".into()),
    }
}

pub(super) fn full_list<'a>(root: &'a Value, kind: &str) -> Result<&'a [Value], String> {
    // The outer HTTP and RPC status can both succeed while req_0 reports 2001
    // and includes a perfectly plausible but unusable empty list.
    require_code(root, "/code", 0)?;
    require_code(root, "/req_0/code", 0)?;
    let (name, _) = section(kind)?;
    root["req_0"]["data"]["body"][name]["list"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "QQ 音乐未返回预期列表，接口可能已改变".into())
}

fn parse_rows(rows: &[Value], kind: &str, limit: usize) -> Result<Vec<SearchResult>, String> {
    let mut seen = HashSet::new();
    let hits = rows
        .iter()
        .filter_map(|row| match kind {
            "song" => parse_song("qq", row),
            _ => artwork::parse_item("qq", kind, row),
        })
        .filter(|row| seen.insert(row.id.clone()))
        .take(limit)
        .collect::<Vec<_>>();
    if !rows.is_empty() && hits.is_empty() {
        return Err("QQ 音乐未返回有效的名称或 MID，接口可能已改变".into());
    }
    Ok(hits)
}

fn suggestions(root: &Value, kind: &str, limit: usize) -> Result<Vec<SearchResult>, String> {
    require_code(root, "/code", 0)?;
    require_code(root, "/subcode", 0)?;
    let (name, _) = section(kind)?;
    let group = &root["data"][name];
    let Some(items) = group["itemlist"].as_array() else {
        if group["count"].as_u64() == Some(0) {
            return Ok(Vec::new());
        }
        return Err("QQ 音乐未返回公开联想列表，接口可能已改变".into());
    };
    parse_rows(items, kind, limit.min(SUGGEST_LIMIT))
}

async fn rpc(client: &Client, payload: Value, timeout: Duration) -> Result<Value, String> {
    let _network = network::acquire_for("qq").await?;
    let response = client
        .post("https://u.y.qq.com/cgi-bin/musicu.fcg")
        .header("Referer", "https://y.qq.com/")
        .json(&payload)
        .timeout(timeout)
        .send()
        .await
        .map_err(network_error)?;
    read_json(response).await
}

fn track_request(id: &str) -> Value {
    json!({"module":"music.pf_song_detail_svr", "method":"get_song_detail_yqq",
        "param":{"song_mid":id}})
}

fn track(root: &Value, index: usize, id: &str) -> Result<SearchResult, String> {
    require_code(root, "/code", 0)?;
    let reply = &root[format!("req_{index}")];
    require_code(reply, "/code", 0)?;
    let item = &reply["data"]["track_info"];
    if item["mid"].as_str() != Some(id) {
        return Err("QQ 音乐返回的歌曲 MID 与请求不符，已忽略该详情".into());
    }
    parse_song("qq", item).ok_or_else(|| "未找到 QQ 音乐歌曲详情".into())
}

pub(super) async fn details(client: &Client, id: &str) -> Result<SearchResult, String> {
    let root = rpc(
        client,
        json!({"req_0":track_request(id)}),
        Duration::from_secs(25),
    )
    .await?;
    track(&root, 0, id)
}

// The suggestion's album section is unrelated to its song section. Get the
// actual album MID, duration and credits using one bounded metadata request.
fn batch_request(hits: &[SearchResult]) -> Value {
    let mut request = json!({});
    for (index, row) in hits.iter().enumerate() {
        request[format!("req_{index}")] = track_request(&row.id);
    }
    request
}

fn enrich(hits: &mut [SearchResult], reply: Result<Value, String>) -> bool {
    let mut complete = true;
    for (index, row) in hits.iter_mut().enumerate() {
        let detail = match &reply {
            Ok(root) => track(root, index, &row.id),
            Err(reason) => Err(reason.clone()),
        };
        match detail {
            Ok(detail) => *row = detail,
            Err(message) => {
                row.warnings
                    .push(format!("QQ 音乐仅保留联想资料：{message}"));
                complete = false;
            }
        }
    }
    complete
}

async fn full_search(
    client: &Client,
    query: &str,
    kind: &str,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    let (_, code) = section(kind)?;
    let request = json!({"req_0": {
        "method":"DoSearchForQQMusicDesktop", "module":"music.search.SearchCgiService",
        "param":{"search_type":code, "query":query, "page_num":1, "num_per_page":limit}
    }});
    let root = rpc(client, request, Duration::from_secs(9)).await?;
    if kind == "song" {
        parse_search("qq", &root, limit)
    } else {
        parse_rows(full_list(&root, kind)?, kind, limit)
    }
}

pub(super) async fn search(
    client: &Client,
    query: &str,
    kind: &str,
    limit: usize,
    key: response_cache::Key,
) -> Result<Vec<SearchResult>, String> {
    let request = client
        .get(SUGGEST)
        .header("Referer", "https://y.qq.com/")
        .query(&[("key", query), ("format", "json")]);
    let mut hits = match http::get(request, "qq", MAX_JSON_BYTES, Duration::from_secs(8)).await {
        Ok(bytes) => suggestions(&parse_json(&bytes)?, kind, limit)?,
        // The suggestion host can be offline while the catalogue is healthy.
        // HTTP denials, TLS validation and malformed results are terminal.
        Err(http::Failure::Timeout) => Vec::new(),
        Err(http::Failure::Transport(error))
            if certificate_issue(&error).is_none()
                && (error.is_connect() || error.is_timeout()) =>
        {
            Vec::new()
        }
        Err(http::Failure::Status(status, _)) if status.as_u16() == 404 => Vec::new(),
        Err(error) => return Err(error.message()),
    };
    let complete = if kind == "song" && !hits.is_empty() {
        let reply = rpc(client, batch_request(&hits), Duration::from_secs(8)).await;
        enrich(&mut hits, reply)
    } else {
        true
    };
    for row in &mut hits {
        row.warnings.push(SUGGEST_NOTICE.into());
    }
    if !complete {
        return Ok(hits);
    }
    // Request a longer full list only when needed. Keep already-verified
    // suggestions if the service explicitly declines or is temporarily busy.
    if hits.len() < limit {
        match full_search(client, query, kind, limit).await {
            Ok(full) if !full.is_empty() => hits = full,
            Err(reason) if hits.is_empty() => return Err(reason),
            Err(reason) => {
                for row in &mut hits {
                    row.warnings
                        .push(format!("QQ 音乐完整搜索未成功：{reason}"));
                }
                return Ok(hits);
            }
            _ => (),
        }
    }
    response_cache::put(key, hits.clone(), Completeness::Complete).await;
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn public() -> Value {
        json!({"code":0,"subcode":0,"data":{
            "song":{"itemlist":[
                {"name":"Skip","mid":"../untrusted"},
                {"name":"One","mid":"Track1","singer":"Artist A"},
                {"name":"Duplicate","mid":"Track1"},
                {"name":"Two","mid":"Track2","singer":"Artist B"}
            ]},
            "album":{"itemlist":[{"mid":"Album1","name":"Other album","singer":"General artist"}]},
            "singer":{"itemlist":[{"mid":"Singer1","name":"Other artist"}]}
        }})
    }

    #[test]
    fn suggested_mids_do_not_cross_categories_or_use_unrelated_album_covers() {
        let body = public();
        let songs = suggestions(&body, "song", 4).unwrap();
        assert_eq!(songs.len(), 2);
        assert_eq!(songs[0].id, "Track1");
        assert_eq!(songs[0].artists, ["Artist A"]);
        assert!(songs[0].album.is_empty() && songs[0].cover_url.is_none());
        assert_eq!(suggestions(&body, "song", 1).unwrap().len(), 1);
        for (kind, mid, prefix) in [("album", "Album1", "T002"), ("artist", "Singer1", "T001")] {
            let hit = &suggestions(&body, kind, 2).unwrap()[0];
            assert_eq!(hit.id, format!("artwork:{kind}:{mid}"));
            assert_eq!(
                hit.cover_url,
                Some(format!(
                    "https://y.gtimg.cn/music/photo_new/{prefix}R500x500M000{mid}.jpg"
                ))
            );
        }
        assert_eq!(
            suggestions(&body, "album", 2).unwrap()[0].artists,
            ["General artist"]
        );
        let mut many = public();
        many["data"]["song"]["itemlist"] = json!(
            (1..=50)
                .map(|id| json!({"name":"Test","mid":format!("id{id}")}))
                .collect::<Vec<_>>()
        );
        assert_eq!(suggestions(&many, "song", 50).unwrap().len(), SUGGEST_LIMIT);
    }

    #[test]
    fn declined_and_malformed_replies_never_masquerade_as_empty_searches() {
        for kind in ["song", "album", "artist"] {
            let mut reply = json!({"code":0,"req_0":{"code":2001,"data":{"body":{
                "song":{"list":[]},"album":{"list":[]},"singer":{"list":[]}
            }}}});
            assert!(full_list(&reply, kind).unwrap_err().contains("2001"));
            reply["req_0"]["code"] = json!(0);
            assert!(full_list(&reply, kind).unwrap().is_empty());
            reply["code"] = json!(1001);
            assert!(full_list(&reply, kind).unwrap_err().contains("1001"));
            let mut denied = public();
            denied["subcode"] = json!(2001);
            assert!(suggestions(&denied, kind, 1).unwrap_err().contains("2001"));
            assert!(suggestions(&json!({"code":0,"subcode":0,"data":{}}), kind, 1).is_err());
        }
    }

    #[test]
    fn batch_details_match_each_mid_and_ignore_wrong_or_failed_entries() {
        let mut songs = suggestions(&public(), "song", 4).unwrap();
        let request = batch_request(&songs);
        assert_eq!(request.as_object().unwrap().len(), 2);
        assert_eq!(request["req_0"]["param"]["song_mid"], "Track1");
        assert_eq!(request["req_1"]["param"]["song_mid"], "Track2");
        let reply = json!({"code":0,
            "req_0":{"code":0,"data":{"track_info":{
                "mid":"Track1","title":"Detail","album":{"name":"Correct album","mid":"Cover1"},
                "interval":145,"singer":[{"name":"Artist A"}]
            }}},
            "req_1":{"code":0,"data":{"track_info":{"mid":"Wrong","title":"Never apply this"}}}
        });
        assert!(!enrich(&mut songs, Ok(reply)));
        assert_eq!(songs[0].album, "Correct album");
        assert_eq!(songs[0].duration_ms, Some(145000));
        assert!(
            songs[0]
                .cover_url
                .as_deref()
                .unwrap()
                .ends_with("Cover1.jpg")
        );
        assert!(songs[0].warnings.is_empty());
        assert_eq!(songs[1].id, "Track2");
        assert_eq!(songs[1].title, "Two");
        assert!(songs[1].warnings[0].contains("MID"));
        let mut fallback = suggestions(&public(), "song", 2).unwrap();
        assert!(!enrich(&mut fallback, Err("离线".into())));
        assert!(fallback.iter().all(|s| s.warnings[0].contains("离线")));
        let denied = json!({"code":0,"req_0":{"code":2001,"data":{"track_info":{"mid":"Track1"}}}});
        assert!(track(&denied, 0, "Track1").unwrap_err().contains("2001"));
    }

    #[test]
    fn full_album_preserves_public_year_and_all_singers() {
        let row = json!({"albumMID":"A1","albumName":"Album","publicTime":"2020-10-01","singer_list":[{"name":"First"},{"name":"Second"}]});
        let albums = parse_rows(&[row], "album", 1).unwrap();
        assert_eq!(albums[0].artists, ["First", "Second"]);
        assert_eq!(albums[0].year.as_deref(), Some("2020"));
        assert!(parse_rows(&[json!({"mid":"A1","singerName":"First"})], "album", 1).is_err());
    }
}
