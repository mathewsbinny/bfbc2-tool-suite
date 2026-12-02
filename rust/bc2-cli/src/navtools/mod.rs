//! Round O4's `navtools` group: NavKit's other tool command lines (`bfbc2-auto-navkit\tools\`: graphstats, hpdcheck,
//! detailed, navparity, navregress, `sample_all`; round PX1: navsample, navboundary, navwater, `navwater_mesh`). Each answers as its Python command line does where the Rust
//! core gives Python's exact answer, and hands the command line to the Python where it does not (matplotlib's
//! pictures, NavKit's builds and measures, the game launches of sampling).

use crate::pyproc::Tool;

pub(crate) mod detailed;
mod graphstats;
mod hpdcheck;
mod navair;
mod navboundary;
mod navnaval;
mod navparity;
mod navplot;
mod navregress;
mod navsample;
mod navsample_offline;
mod navvehicle;
mod navwalk;
mod navwater;
mod navwater_mesh;
#[allow(dead_code)]
pub mod pycommon;
mod sample_all;

/// The group's tools.
pub const TOOLS: &[Tool] = &[
    Tool {
        name: "graphstats",
        script: "bfbc2-auto-navkit\\tools\\graphstats.py",
        log: None,
        run: graphstats::run,
    },
    Tool {
        name: "hpdcheck",
        script: "bfbc2-auto-navkit\\tools\\hpdcheck.py",
        log: None,
        run: hpdcheck::run,
    },
    Tool {
        name: "detailed",
        script: "bfbc2-auto-navkit\\tools\\detailed.py",
        log: None,
        run: detailed::run,
    },
    Tool {
        name: "navparity",
        script: "bfbc2-auto-navkit\\tools\\navparity.py",
        log: Some("navparity"),
        run: navparity::run,
    },
    Tool {
        name: "navregress",
        script: "bfbc2-auto-navkit\\tools\\navregress.py",
        log: Some("navregress"),
        run: navregress::run,
    },
    Tool {
        name: "navboundary",
        script: "bfbc2-auto-navkit\\tools\\navboundary.py",
        log: Some("navboundary"),
        run: navboundary::run,
    },
    Tool {
        name: "navsample",
        script: "bfbc2-auto-navkit\\tools\\navsample.py",
        log: Some("navsample"),
        run: navsample::run,
    },
    Tool {
        name: "navsample_offline",
        script: "bfbc2-auto-navkit\\tools\\navsample_offline.py",
        log: Some("navsample_offline"),
        run: navsample_offline::run,
    },
    Tool {
        name: "navvehicle",
        script: "bfbc2-auto-navkit\\tools\\navvehicle.py",
        log: Some("navvehicle"),
        run: navvehicle::run,
    },
    Tool {
        name: "navnaval",
        script: "bfbc2-auto-navkit\\tools\\navnaval.py",
        log: Some("navnaval"),
        run: navnaval::run,
    },
    Tool {
        name: "navair",
        script: "bfbc2-auto-navkit\\tools\\navair.py",
        log: Some("navair"),
        run: navair::run,
    },
    Tool {
        name: "navwalk",
        script: "bfbc2-auto-navkit\\tools\\navwalk.py",
        log: Some("navwalk"),
        run: navwalk::run,
    },
    Tool {
        name: "navwater",
        script: "bfbc2-auto-navkit\\tools\\navwater.py",
        log: Some("navwater"),
        run: navwater::run,
    },
    Tool {
        name: "navwater_mesh",
        script: "bfbc2-auto-navkit\\tools\\navwater_mesh.py",
        log: Some("navwater_mesh"),
        run: navwater_mesh::run,
    },
    Tool {
        name: "sample_all",
        script: "bfbc2-auto-navkit\\tools\\sample_all.py",
        log: None,
        run: sample_all::run,
    },
];
