//! 命令行入口：子命令分发 + 共享助手。
//! 子命令实现见 ；数据文件与 GUI 共用（exe 同目录）。
//!
//! 青龙定时任务：首次 `login --user .. --pass .. --remember`，之后定时 `run`
//! 即可（会话失效且已记住凭据时自动重登）。

mod cmds;

use crate::api::client::ApiClient;
use crate::api::model::{self, Session};
use crate::api::records::RecordRow;

pub fn main(args: Vec<String>) -> i32 {
    cmds::dispatch(args)
}

fn usage() {
    println!(
        r#"XieRun CLI（full 构建无参数启动 GUI）

  login   --user <手机号> --pass <密码> [--remember]
                                           登录并保存会话；--remember 同时保存凭据供自动重登
  logout                                   登出并清理本地会话
  accounts                                 列出本地账号、活动账号和设备绑定摘要
  account-use    --user <手机号>           切换活动账号（后续 run 使用该账号和专属设备）
  account-remove --user <手机号>           删除本地账号及其独立设备绑定
  run    [--dist km] [--pace 秒/km] [--altitude 米或min-max] [--ago 分钟] [--days-ago 0-3 --time HH:MM] [--face 0|1] [--seed n] [--route legacy|road]
                                           跑步全链：策略-点位-轨迹-提交-OBS-验证（--route 选择路线算法）
  run-all [--only A,B] [--exclude C,D] [--stop-on-error] [run 的全部参数]
                                            依次切换本地账号并执行同一轮跑步；默认失败后继续
  network-build --tracks <目录或文件> [--base-osm <osm>] --out <osm>
                [--report <json>] [--manifest <json>]
                [--include-date YYYY-MM-DD,...] [--exclude-date YYYY-MM-DD,...]
                [--include-file 关键词,...] [--exclude-file 关键词,...]
                合并多份历史 OBS 轨迹生成候选 WGS84 路网（不会上传）
  network-edit --network <osm> --edits <json> --out <osm> [--report <json>]
                按手动路径 JSON 补路网；坐标默认 [lat, lon] WGS84
  network-connect --network <osm> --out <osm> [--max-gap-m 50] [--report <json>]
                自动连接最近的不同连通分量，并记录新增连接
  network-validate --network <osm> [--points <json>] [--point-frame auto|bd09|gcj02|wgs84] [--snap-m 30] [--out <json>]
                校验路网连通性、打卡点吸附距离与可规划性
  route-build [--dist 米] [--rugged 0-1] [--seed n] [--points <json>] [--out <osm>]
                                            按 checkpoints.json 打卡点生成闭环路网
                                            （写 route.osm WGS84 + route.outline BD-09，更新 config.osm_path）
  template --file <GPX/JSON>                本地读取真实记录，分析海拔（不会上传）
  track-sample [--dist m] [--dur s] [--seed n] [--route legacy|road]
               [--points <点位json>] [--net <osm>] [--out <file>]
                                            本地生成一条轨迹样本并统计间距/丢星点分布
                                            （对照真人形态用，不联网不上传）
  probe  <points|fence|policy|zones|gmttime|ai> [--dist m] [--sport n] [--area id]
                                            只读探测：打印该协议域的真实响应
                                            （points 会逐个候选端点试探，排查打卡点拉不起来）
  ai-list                                  AI 运动项目列表
  ai     --sport <id> [--mode min|count] [--score n]
                                           AI 运动：min 按分钟 1-30；count 按次 5-1000 步长 5
  records                                  跑步记录列表
  ai-records --sport <id>                  AI 运动记录（按天分组）
  semester                                 学期完成度
  score                                    有效成绩（有效次数 / 有效里程 / 达标状态）
  cheat  [--page n]                        违规自查
  rank   main   --type 1|2|3 --sort 1|2 [--gender 0|1] [--date YYYY-MM-DD]
                                           排行榜（1个人 2班级 3院系；1日 2月）
  rank   indoor --range 1|2|3 [--gender 0|1]
                                           室内榜（1日 2周 3月）
  rank   history --sort 1|2 [--gender 0|1] 历史榜
  update [--check]                        检查更新；默认下载并自替换（--check 仅检查）

当天榜单通常在有效里程产生后才有数据；run 默认随机 1.0~1.5 km / 6~8 分配速 / 30-300 分钟前。
批量流程：login --user A --pass ... --remember；account-use --user A；run ...；
          account-use --user B；run ...。每个账号首次登录时会创建并固定独立 DeviceId。
一键批量：先为各账号保存凭据或有效会话，再执行 run-all；可用 --only/--exclude 控制名单。"#
    );
}

pub(crate) fn parse_flags(rest: &[&str]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let k = rest[i].trim_start_matches('-').to_string();
        let v = rest
            .get(i + 1)
            .filter(|n| !n.starts_with('-') && *n != &"")
            .map(|s| s.to_string());
        match v {
            Some(v) => {
                out.push((k, v));
                i += 2;
            }
            None => {
                out.push((k, "1".into()));
                i += 1;
            }
        }
    }
    out
}

pub(crate) fn get<'a>(flags: &'a [(String, String)], name: &str) -> Option<&'a str> {
    flags
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

pub(crate) fn logger() -> impl FnMut(&str) {
    |s: &str| println!("{}", crate::textlog::clean(s))
}

pub(crate) fn silent() -> impl FnMut(&str) {
    |_s: &str| {}
}

/// 自动登录（GUI 记住密码 / login --remember 落盘的凭据）。
pub(crate) fn auto_login(identity: &model::HeaderIdentity) -> Result<Session, String> {
    let account = model::active_account().ok_or("未找到本地活动账号")?;
    if account.remember && !account.username.is_empty() && !account.password.is_empty() {
        println!(
            "[login] 使用账号 {} 的已保存凭据自动登录…",
            account.username
        );
        let mut client = ApiClient::new(identity.clone(), None);
        return crate::api::login::login(
            &mut client,
            &account.username,
            &account.password,
            &mut silent(),
        );
    }
    Err(format!(
        "活动账号 {} 未登录且未保存密码：先执行 login --user <账号> --pass <密码> --remember",
        if account.username.is_empty() {
            "<空>"
        } else {
            &account.username
        }
    ))
}

/// 构造已登录客户端；本地会话失效时自动重登一次。
pub(crate) fn make_client() -> Result<ApiClient, String> {
    let identity = model::load_identity();
    let client = {
        let sess = model::load_session();
        if sess.is_logged_in() {
            ApiClient::new(identity, Some(sess))
        } else {
            let s = auto_login(&identity)?;
            ApiClient::new(identity, Some(s))
        }
    };
    // 不做前置健康检查：业务错误（如新账号无学期数据）不等于会话过期，
    // 贸然重登会把好 session 删掉并触发 10121。会话真正过期时业务接口
    // 自然返回 401，由调用方处理。
    Ok(client)
}

pub(crate) fn now_ms() -> i64 {
    crate::crypto::envelope::now_ms()
}

pub(crate) fn fmt_hms(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

pub(crate) fn print_rows(rows: &[RecordRow]) {
    println!(
        "{:<16} {:>8} {:>8} {:>6} {:>6} {:>4} rrid",
        "时间", "距离m", "时长", "配速", "步频", "达标"
    );
    for r in rows {
        let t = fmt_hms(r.start_time)[5..].to_string();
        let pace = if r.total_dis > 0.0 && r.total_time > 0 {
            let p = r.total_time as f64 / (r.total_dis / 1000.0);
            format!("{}:{:02}", (p / 60.0) as i64, (p as i64) % 60)
        } else {
            "-".into()
        };
        println!(
            "{:<16} {:>8.0} {:>8} {:>6} {:>6} {:>4} {}",
            t,
            r.total_dis,
            format!(
                "{}:{:02}:{:02}",
                r.total_time / 3600,
                r.total_time % 3600 / 60,
                r.total_time % 60
            ),
            pace,
            r.avg_step_freq,
            if r.complete { "是" } else { "否" },
            r.rrid
        );
    }
}

pub(crate) fn jstr(v: &serde_json::Value, keys: &[&str]) -> String {
    for k in keys {
        match v.get(k) {
            Some(serde_json::Value::String(s)) => return s.clone(),
            Some(serde_json::Value::Number(n)) => return n.to_string(),
            _ => {}
        }
    }
    "-".into()
}

pub(crate) fn parse_pace(v: &str) -> f32 {
    if let Some((m, s)) = v.split_once(':') {
        m.parse::<f32>().unwrap_or(0.0) * 60.0 + s.parse::<f32>().unwrap_or(0.0)
    } else {
        v.parse().unwrap_or(0.0)
    }
}
