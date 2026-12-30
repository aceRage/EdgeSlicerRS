//! A pretend Bambu Lab printer in the Device tab (PretendPrinterTools.cpp).

use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};

use crate::{
    mcp::{
        Fail, Mcp, Reply,
        catalogue::{Entry, Guard},
        jobs::Job,
        pretend,
    },
    test_mode,
};

const HERE: &str = "Different here: the printer is among the app's Bambu Lab printers under Device while it is loaded; its \
page is read by widget_list as any other, and its controls are clicked by widget_click. `nozzle_temps` has the nozzle in use.";

pub const TOOLS: &[Entry] = &[
    Entry {
        name: "pretend_printer_load",
        guard: Guard::Change,
        run: load,
        here: HERE,
    },
    Entry {
        name: "pretend_printer_report",
        guard: Guard::Recover,
        run: report,
        here: "",
    },
    Entry {
        name: "pretend_printer_state",
        guard: Guard::Look,
        run: state,
        here: "",
    },
    Entry {
        name: "pretend_printer_remove",
        guard: Guard::Change,
        run: remove,
        here: "",
    },
];

fn need_test_mode() -> Result<(), Fail> {
    if test_mode::enabled() || cfg!(test) {
        return Ok(());
    }
    let text = "A pretend printer works only in agent test mode";
    Err(Fail::new("not_test_mode", text))
}

fn told(mcp: &Mcp) -> Value {
    let printer = mcp.session.agent_pretend();
    let mut reply = pretend::printer().commands();
    reply["loaded"] = json!(!printer.is_null());
    if !printer.is_null() {
        reply["printer"] = printer;
    }
    reply["refused_total"] = json!(test_mode::refused());
    reply
}

/// A Bambu Lab printer's project has the page of one under Device.
fn device_page(mcp: &Mcp) -> bool {
    (mcp.ask("device_info", json!({}))).is_ok_and(|info| info["family"] == "bambu")
}

fn load(mcp: &Arc<Mcp>, args: &Value, _: &Job) -> Result<Reply, Fail> {
    need_test_mode()?;
    let key = args["sample"].as_str().unwrap_or_default();
    let sample = pretend::sample(key).ok_or_else(|| {
        Fail::new(
            "invalid_argument",
            format!("sample is x1c, a1, h2d or h3c, not {key}"),
        )
    })?;
    (mcp.session.agent_pretend_load(sample)).map_err(|error| Fail::new("not_selected", error))?;
    // It reports as soon as it is asked to.
    for _ in 0..60 {
        if mcp.session.agent_pretend()["print_status"] != "" {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let page = device_page(mcp);
    mcp.shown(page.then_some("device"))?;
    let mut reply = told(mcp);
    reply["printer"]["device_page"] = json!(page);
    if !page {
        reply["note"] = json!(
            "The Device tab shows Bambu's page only with a Bambu printer preset selected: vendor_list, preset_add_system, \
             preset_select, then load again."
        );
    }
    Ok(reply.into())
}

fn need_printer() -> Result<(), Fail> {
    need_test_mode()?;
    if pretend::printer().loaded().is_none() {
        let text = "No pretend printer is loaded: pretend_printer_load first";
        return Err(Fail::new("no_pretend_printer", text));
    }
    Ok(())
}

fn report(mcp: &Arc<Mcp>, args: &Value, own: &Job) -> Result<Reply, Fail> {
    need_printer()?;
    if mcp.dialogs().is_empty() {
        mcp.may_change(&own.id)?;
    }
    let dropped = (pretend::printer().report(&args["report"]))
        .map_err(|why| Fail::new("invalid_argument", why))?;
    // The client reads it on a thread of its own.
    std::thread::sleep(Duration::from_millis(100));
    let mut reply = told(mcp);
    if !dropped.is_empty() {
        reply["dropped"] = json!(dropped);
    }
    Ok(reply.into())
}

fn state(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    need_test_mode()?;
    Ok(told(mcp).into())
}

fn remove(mcp: &Arc<Mcp>, _: &Value, _: &Job) -> Result<Reply, Fail> {
    need_printer()?;
    (mcp.session.agent_pretend_remove()).map_err(|error| Fail::new("refused", error))?;
    mcp.shown(None)?;
    Ok(told(mcp).into())
}
