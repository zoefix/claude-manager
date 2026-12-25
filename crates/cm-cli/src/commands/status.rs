use cm_proto::method;
use cm_proto::{InstanceView, RuntimeKind, SystemStatus};

use super::accounts::accounts_table;
use crate::app::{App, Failure};
use crate::output::{DIM, WARN};

/// `cm` and `cm status`. The bare command adds a hint about what to do next.
pub(crate) async fn overview(app: &mut App, with_hint: bool) -> Result<i32, Failure> {
    let status = app.call::<method::SystemStatus>(()).await?;
    let instances = app.call::<method::InstanceList>(()).await?;
    let proxies = app.call::<method::ProxyList>(()).await?;
    let texts = app.texts();
    print_service(app, &status);
    println!();
    if instances.is_empty() {
        println!("{}", texts.get("status.no_accounts"));
    } else {
        anstream::print!("{}", accounts_table(texts, &instances, &proxies).render());
    }
    if with_hint {
        println!();
        let hint = next_step(app, &instances, proxies.is_empty());
        anstream::println!("{DIM}{hint}{DIM:#}");
    }
    Ok(0)
}

pub(crate) fn print_service(app: &App, status: &SystemStatus) {
    let texts = app.texts();
    println!(
        "{}",
        texts.format(
            "status.service",
            &[("version", &status.daemon_version), ("pid", &status.pid)]
        )
    );
    if status.recovered_from_crash {
        anstream::println!("{WARN}{}{WARN:#}", texts.get("status.recovered"));
    }
    if status.runtime == RuntimeKind::Fake {
        anstream::println!("{DIM}{}{DIM:#}", texts.get("status.simulated"));
    }
    println!(
        "{}",
        texts.format(
            "status.counts",
            &[
                ("accounts", &status.instances),
                ("running", &status.running),
                ("sessions", &status.sessions)
            ]
        )
    );
}

fn next_step(app: &App, instances: &[InstanceView], has_no_proxy: bool) -> String {
    let texts = app.texts();
    match instances.first() {
        None if has_no_proxy => texts.get("hint.add_proxy").to_owned(),
        None => texts.get("hint.create_account").to_owned(),
        Some(first) => texts.format("hint.run_claude", &[("command", &first.instance.command())]),
    }
}
