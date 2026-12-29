//! The controller's protocol trace.

use openspindle_machine::core::trace as core;
use openspindle_ports as ports;

use super::MachineAdapter;

fn trace_entry(entry: &core::TraceEntry) -> ports::TraceEntry {
    ports::TraceEntry {
        at: if entry.at.is_finite() && entry.at > 0.0 { entry.at.round() as u64 } else { 0 },
        direction: match entry.direction {
            core::TraceDirection::Sent => ports::TraceDirection::Sent,
            core::TraceDirection::Received => ports::TraceDirection::Received,
            core::TraceDirection::Note => ports::TraceDirection::Note,
        },
        text: entry.text.clone(),
    }
}

pub(super) fn protocol_trace(adapter: &MachineAdapter) -> Vec<ports::TraceEntry> {
    adapter.handle.protocol_trace().iter().map(trace_entry).collect()
}
