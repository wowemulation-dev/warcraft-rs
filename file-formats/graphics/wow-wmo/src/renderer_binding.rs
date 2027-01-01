//! Pinned scene-renderer vtable `+0x188`/`+0x180` dispatch internals.
//!
//! Candidate renderer vtable `0x144325fe8` (interface subobject inside the
//! main renderer at `+0x2040`) provides:
//!
//! - slot `+0x188` (`0x143481170..0x1434811b2`): material bind command;
//!   reads the renderer device pointer at `[this-0x2038] = [main+8]`,
//!   checks the global enable byte at `0x144e96c49`, reads material
//!   resource `+0x00`, `+0x30` (object pointer), `+0x40`, builds the
//!   command `{qword object_base + field_40, dword material_id, dword
//!   command_code}` (`0x39` when sub-index is `1`, else `0x2a`) and
//!   calls command-list slot `+0x158`; optional resource `[object+0x58]`
//!   is queued through `0x1434bfe70`;
//! - slot `+0x180` (`0x1434811c0..0x143481350`): model submit command;
//!   walks 24-byte descriptors until the count or the first null object,
//!   builds 16-byte records `{qword model_data_base + (object+0x40 +
//!   descriptor+0x10), dword handle_state, dword model_word}`, queues
//!   optional resources, and calls command-list slot `+0x160` with
//!   `{mode=edx, count, record array}`.

use std::collections::BTreeMap;

/// Pinned renderer interface vtable base (`0x144325fe8`).
pub const WMO_RENDERER_VTABLE_BASE: usize = 0x1443_25fe8;
/// Device pointer back-reference relative to the interface pointer
/// (`[this-0x2038] = [main+0x08]`).
pub const WMO_RENDERER_INTERFACE_DEVICE_OFFSET: usize = 0x2038;
/// Main renderer base offset from the interface subobject (`0x2040`).
pub const WMO_RENDERER_INTERFACE_MAIN_OFFSET: usize = 0x2040;
/// Global dispatch-enable byte address (`0x144e96c49`).
pub const WMO_RENDERER_ENABLE_FLAG_ADDRESS: usize = 0x144e_96c49;
/// Device command-list pointer offset (`+0x30`).
pub const WMO_RENDERER_DEVICE_COMMAND_LIST_OFFSET: usize = 0x30;
/// Device resource-queue pointer offset (`+0x60`).
pub const WMO_RENDERER_DEVICE_RESOURCE_QUEUE_OFFSET: usize = 0x60;
/// Command-list material-bind slot (`+0x158`).
pub const WMO_RENDERER_COMMAND_BIND_SLOT: usize = 0x158;
/// Command-list model-submit slot (`+0x160`).
pub const WMO_RENDERER_COMMAND_SUBMIT_SLOT: usize = 0x160;
/// Command-list batch-draw slot (`+0x68`).
pub const WMO_RENDERER_COMMAND_BATCH_SLOT: usize = 0x68;
/// Material command id when sub-index is `1`.
pub const WMO_RENDERER_MATERIAL_ID_SUBINDEX_ONE: u32 = 0x39;
/// Material command id for all other sub-index values.
pub const WMO_RENDERER_MATERIAL_ID_DEFAULT: u32 = 0x2a;
/// Material command payload size (`16` bytes).
pub const WMO_RENDERER_MATERIAL_COMMAND_SIZE: usize = 0x10;
/// Submit record size (`16` bytes).
pub const WMO_RENDERER_SUBMIT_RECORD_SIZE: usize = 0x10;
/// Renderer interface palette-acquire slot (`+0x1c8`).
pub const WMO_RENDERER_SLOT_PALETTE_ACQUIRE: usize = 0x1c8;
/// Renderer interface palette-commit slot (`+0x1d0`).
pub const WMO_RENDERER_SLOT_PALETTE_COMMIT: usize = 0x1d0;
/// Renderer interface batch-draw slot (`+0x1b0`).
pub const WMO_RENDERER_SLOT_BATCH_DRAW: usize = 0x1b0;
/// Palette slot stride (`0xe` entries per palette group).
pub const WMO_RENDERER_PALETTE_SLOT_STRIDE: u16 = 0xe;
/// Palette allocation limit argument (`0x100`).
pub const WMO_RENDERER_PALETTE_LIMIT: u32 = 0x100;
/// Renderer batch-draw gate function (`0x14347dc90`).
pub const WMO_RENDERER_BATCH_GATE_ADDRESS: usize = 0x1434_7dc90;
/// Renderer gate-object pointer offset (`main+0x978`).
pub const WMO_RENDERER_GATE_OBJECT_OFFSET: usize = 0x978;
/// Renderer batch accumulator dword offset (`main+0x2328`).
pub const WMO_RENDERER_BATCH_ACCUMULATOR_OFFSET: usize = 0x2328;
/// Renderer batch block-bits dword offset (`main+0x38`).
pub const WMO_RENDERER_BATCH_BLOCK_BITS_OFFSET: usize = 0x38;
/// Renderer batch block-index byte offset (`main+0x3d`).
pub const WMO_RENDERER_BATCH_BLOCK_INDEX_OFFSET: usize = 0x3d;
/// Renderer failure-flag byte offset (`main+0x211c`).
pub const WMO_RENDERER_FAILURE_FLAGS_OFFSET: usize = 0x211c;
/// Gate-object state byte offset (`+0x08`).
pub const WMO_RENDERER_GATE_STATE_OFFSET: usize = 0x08;
/// Gate-object payload pointer offset (`+0x10`).
pub const WMO_RENDERER_GATE_PAYLOAD_OFFSET: usize = 0x10;
/// Gate-object batch table-index byte offset (`+0x4e`).
pub const WMO_RENDERER_GATE_TABLE_INDEX_OFFSET: usize = 0x4e;
/// Device pending-command dword offset (`+0x50`).
pub const WMO_RENDERER_DEVICE_PENDING_OFFSET: usize = 0x50;
/// Device prepare subobject offset passed to `0x1434e2e00` (`+0xf8`).
pub const WMO_RENDERER_DEVICE_PREPARE_OFFSET: usize = 0xf8;
/// TLS trace slot offset added to `gs:[0x58]` (`0x6660`).
pub const WMO_RENDERER_TLS_TRACE_SLOT_OFFSET: usize = 0x6660;
/// Batch subtrahend table base (`0x143fac770`), 8 pinned dwords.
pub const WMO_RENDERER_BATCH_SUBTRAHEND_TABLE_ADDRESS: usize = 0x143f_ac770;
/// Batch divisor table base (`0x143fac788`), 8 pinned dwords.
pub const WMO_RENDERER_BATCH_DIVISOR_TABLE_ADDRESS: usize = 0x143f_ac788;
/// Pinned subtrahends indexed by gate-object `+0x4e`.
pub const WMO_RENDERER_BATCH_SUBTRAHENDS: [u32; 8] = [0, 0, 1, 0, 2, 0, 1, 2];
/// Pinned divisors indexed by gate-object `+0x4e`.
pub const WMO_RENDERER_BATCH_DIVISORS: [u32; 8] = [1, 2, 1, 3, 1, 0, 0xc, 0x13];
/// Resource queue default capacity (`0x1000`).
pub const WMO_RENDERER_RESOURCE_QUEUE_DEFAULT: u32 = 0x1000;
/// Resource queue capacity growth (`1.5` f32).
pub const WMO_RENDERER_RESOURCE_QUEUE_GROWTH: f32 = 1.5;

/// Optional resource bitset state at resource `+0x28` and `[+8]` resident gate.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererOptionalResourceState {
    pub resident: bool,
    pub bitset: Vec<u64>,
}

/// Device resource queue (`device+0x60`) state consumed by `0x1434bfe70`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererResourceQueue {
    pub id: u32,
    pub capacity: u32,
    pub items: Vec<u64>,
    pub grow_count: u32,
}

/// Material object at material resource `+0x30`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererMaterialObject {
    pub base: u64,
    pub offset: u32,
    pub optional_resource: Option<u64>,
}

/// Material resource object passed as `rdx` to renderer slot `+0x188`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererMaterialResource {
    pub id: u32,
    pub object: WmoRendererMaterialObject,
}

/// Command emitted to command-list slot `+0x158`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererMaterialBindCommand {
    pub slot: usize,
    pub address: u64,
    pub material_id: u32,
    pub sub_index: u8,
    pub command_code: u32,
}

/// Submit model object at descriptor `+0x00`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererSubmitObject {
    pub model_data_base: u64,
    pub offset: u32,
    pub optional_resource: Option<u64>,
}

/// Typed 24-byte model submit descriptor (renderer side).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererSubmitDescriptor {
    pub object: Option<WmoRendererSubmitObject>,
    pub model_word: u32,
    pub reserved: u32,
    pub handle_state: u32,
}

/// One 16-byte submitted model record passed to command-list slot `+0x160`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererSubmitRecord {
    pub address: u64,
    pub handle_state: u32,
    pub model_word: u32,
}

/// Command emitted to command-list slot `+0x160`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoRendererSubmitCommand {
    pub slot: usize,
    pub mode: u32,
    pub count: u32,
    pub records: Vec<WmoRendererSubmitRecord>,
}

/// Result of the palette allocator call `0x1434768c0` consumed by `+0x1c8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererPaletteAllocation {
    pub data: u64,
    pub count: u32,
}

/// One palette slot written by `+0x1c8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererPaletteSlot {
    pub data: u64,
    pub count: u32,
    pub limit: u32,
}

/// Result of palette acquire `+0x1c8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererPaletteAcquireResult {
    pub palette_index: u8,
    pub range: u8,
    pub stored: bool,
    pub slot: Option<WmoRendererPaletteSlot>,
}

/// Result of palette commit `+0x1d0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererPaletteCommitResult {
    pub palette_index: u8,
    pub range: u8,
    pub bit_set: bool,
    pub slot_present: bool,
}

/// Forwarded command record for command-list slot `+0x68` (`+0x1b0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererBatchDrawCommand {
    pub slot: usize,
    pub batch_word: u32,
    pub arg_r8: u32,
    pub batch_dword: u32,
    pub stack_arg_5: u32,
    pub stack_arg_6: u32,
    pub byte_arg_7: u8,
}

/// Gate object at `main+0x978` consumed by `0x14347dc90` and `+0x1b0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererBatchGateObject {
    /// Byte at object `+0x00` (other paths test it as a type).
    pub kind: u8,
    /// Byte at object `+0x08`; gate passes only when this is `1`.
    pub state: u8,
    /// Qword read through pointer at object `+0x10`; `None` means null.
    pub payload: Option<u64>,
    /// Byte at object `+0x4e` indexing the subtrahend/divisor tables.
    pub table_index: u8,
}

/// Typed result of the full renderer `+0x1b0` batch-draw path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererBatchDrawOutcome {
    pub gate_passed: bool,
    pub failure_flags: u8,
    pub table_index: u8,
    pub subtrahend: u32,
    pub divisor: u32,
    pub quotient: u32,
    pub delta: u32,
    pub accumulator: u32,
    pub block_bit: u32,
    pub block_bits: u32,
    pub divide_by_zero: bool,
    pub flush_called: bool,
    pub prepare_called: bool,
    pub flush_calls: u32,
    pub prepare_calls: u32,
    pub trace_arg: u8,
    pub tls_guard_cleared: bool,
    pub command: Option<WmoRendererBatchDrawCommand>,
}

/// Mutable renderer command/resource queue state for the pinned internals.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererDispatchState {
    pub enabled: bool,
    pub device_present: bool,
    pub queue: WmoRendererResourceQueue,
    pub resources: BTreeMap<u64, WmoRendererOptionalResourceState>,
    pub palette_slots: BTreeMap<(u8, u8), WmoRendererPaletteSlot>,
    pub palette_masks_a: BTreeMap<u8, u32>,
    pub palette_masks_b: BTreeMap<u8, u32>,
    pub gate_object: Option<WmoRendererBatchGateObject>,
    pub failure_flags: u8,
    pub batch_accumulator: u32,
    pub batch_block_index: u8,
    pub batch_block_bits: u32,
    pub device_pending_commands: u32,
    pub device_flush_calls: u32,
    pub device_prepare_calls: u32,
    pub tls_guard_active: bool,
}

impl WmoRendererDispatchState {
    /// Create dispatch state with queue id/capacity and optional resources.
    #[must_use]
    pub fn new(
        enabled: bool,
        device_present: bool,
        queue_id: u32,
        queue_capacity: u32,
        resources: impl IntoIterator<Item = (u64, bool)>,
    ) -> Self {
        let resources = resources
            .into_iter()
            .map(|(token, resident)| {
                (
                    token,
                    WmoRendererOptionalResourceState {
                        resident,
                        bitset: Vec::new(),
                    },
                )
            })
            .collect();
        Self {
            enabled,
            device_present,
            queue: WmoRendererResourceQueue {
                id: queue_id,
                capacity: queue_capacity,
                items: Vec::new(),
                grow_count: 0,
            },
            resources,
            palette_slots: BTreeMap::new(),
            palette_masks_a: BTreeMap::new(),
            palette_masks_b: BTreeMap::new(),
            gate_object: None,
            failure_flags: 0,
            batch_accumulator: 0,
            batch_block_index: 0,
            batch_block_bits: 0,
            device_pending_commands: 0,
            device_flush_calls: 0,
            device_prepare_calls: 0,
            tls_guard_active: false,
        }
    }

    /// Reproduce the full gate `0x14347dc90` against `main+0x978`.
    pub fn batch_gate(&mut self) -> bool {
        let passes = if !self.enabled {
            false
        } else {
            match &self.gate_object {
                Some(object) if object.state != 2 => {
                    let payload = object.payload.unwrap_or(0) & 0x0000_ffff_ffff_ffff;
                    object.state == 1 && payload != 0
                }
                _ => false,
            }
        };
        if !passes {
            self.failure_flags |= 1;
        }
        passes
    }

    /// Reproduce the full renderer `+0x1b0` batch-draw path:
    /// gate, table lookup/division, accumulator update, block bit,
    /// device flush/prepare hooks, and command-list slot `+0x68`
    /// forwarding.
    pub fn dispatch_batch_draw_full(
        &mut self,
        batch_word: u32,
        arg_r8: u32,
        batch_dword: u32,
        stack_arg_5: u32,
        stack_arg_6: u32,
        trace_arg: u8,
    ) -> WmoRendererBatchDrawOutcome {
        let gate_passed = self.batch_gate();
        let table_index = self.gate_object.map_or(0, |object| object.table_index);
        let subtrahend = usize::from(table_index)
            .checked_sub(0)
            .and_then(|index| WMO_RENDERER_BATCH_SUBTRAHENDS.get(index))
            .copied()
            .unwrap_or(0);
        let divisor = usize::from(table_index)
            .checked_sub(0)
            .and_then(|index| WMO_RENDERER_BATCH_DIVISORS.get(index))
            .copied()
            .unwrap_or(0);
        let mut outcome = WmoRendererBatchDrawOutcome {
            gate_passed,
            failure_flags: self.failure_flags,
            table_index,
            subtrahend,
            divisor,
            quotient: 0,
            delta: 0,
            accumulator: self.batch_accumulator,
            block_bit: 0,
            block_bits: self.batch_block_bits,
            divide_by_zero: false,
            flush_called: false,
            prepare_called: false,
            flush_calls: self.device_flush_calls,
            prepare_calls: self.device_prepare_calls,
            trace_arg,
            tls_guard_cleared: false,
            command: None,
        };
        if !gate_passed {
            return outcome;
        }
        if divisor == 0 {
            outcome.divide_by_zero = true;
            outcome.failure_flags = self.failure_flags;
            return outcome;
        }
        let quotient = if divisor == 1 {
            batch_word
        } else {
            batch_word / divisor
        };
        let delta = quotient.wrapping_sub(subtrahend).wrapping_mul(arg_r8);
        self.batch_accumulator = self.batch_accumulator.wrapping_add(delta);
        let block_bit = 1u32 << (self.batch_block_index & 31);
        self.batch_block_bits |= block_bit;
        self.tls_guard_active = true;
        outcome.quotient = quotient;
        outcome.delta = delta;
        outcome.accumulator = self.batch_accumulator;
        outcome.block_bit = block_bit;
        outcome.block_bits = self.batch_block_bits;
        if self.device_pending_commands != 0 {
            outcome.flush_called = true;
            self.device_flush_calls = self.device_flush_calls.wrapping_add(1);
        }
        outcome.prepare_called = true;
        self.device_prepare_calls = self.device_prepare_calls.wrapping_add(1);
        outcome.flush_calls = self.device_flush_calls;
        outcome.prepare_calls = self.device_prepare_calls;
        outcome.command = Some(WmoRendererBatchDrawCommand {
            slot: WMO_RENDERER_COMMAND_BATCH_SLOT,
            batch_word,
            arg_r8,
            batch_dword,
            stack_arg_5,
            stack_arg_6,
            byte_arg_7: trace_arg,
        });
        self.tls_guard_active = false;
        outcome.tls_guard_cleared = !self.tls_guard_active;
        outcome
    }

    /// Reproduce renderer vtable `+0x1c8` palette acquire.
    pub fn acquire_palette(
        &mut self,
        palette_index: u8,
        range: u8,
        limit: u32,
        allocation: Option<&WmoRendererPaletteAllocation>,
    ) -> WmoRendererPaletteAcquireResult {
        let Some(allocation) = allocation else {
            return WmoRendererPaletteAcquireResult {
                palette_index,
                range,
                stored: false,
                slot: None,
            };
        };
        let slot = WmoRendererPaletteSlot {
            data: allocation.data,
            count: allocation.count,
            limit,
        };
        self.palette_slots.insert((palette_index, range), slot);
        WmoRendererPaletteAcquireResult {
            palette_index,
            range,
            stored: true,
            slot: Some(slot),
        }
    }

    /// Reproduce renderer vtable `+0x1d0` palette commit masks.
    pub fn commit_palette(
        &mut self,
        palette_index: u8,
        range: u8,
    ) -> WmoRendererPaletteCommitResult {
        let slot_present = self.palette_slots.contains_key(&(palette_index, range));
        if !slot_present && self.enabled {
            return WmoRendererPaletteCommitResult {
                palette_index,
                range,
                bit_set: false,
                slot_present,
            };
        }
        let bit = 1u32 << (range & 31);
        *self.palette_masks_a.entry(palette_index).or_insert(0) |= bit;
        *self.palette_masks_b.entry(palette_index).or_insert(0) |= bit;
        WmoRendererPaletteCommitResult {
            palette_index,
            range,
            bit_set: true,
            slot_present,
        }
    }

    /// Reproduce renderer vtable `+0x1b0` batch draw forwarding to
    /// command-list slot `+0x68` after the `0x14347dc90` gate.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_batch_draw(
        &self,
        gate_passed: bool,
        batch_word: u32,
        arg_r8: u32,
        batch_dword: u32,
        stack_arg_5: u32,
        stack_arg_6: u32,
        byte_arg_7: u8,
    ) -> Option<WmoRendererBatchDrawCommand> {
        if !gate_passed {
            return None;
        }
        Some(WmoRendererBatchDrawCommand {
            slot: WMO_RENDERER_COMMAND_BATCH_SLOT,
            batch_word,
            arg_r8,
            batch_dword,
            stack_arg_5,
            stack_arg_6,
            byte_arg_7,
        })
    }

    fn queue_optional_resource(&mut self, token: Option<u64>) -> bool {
        let Some(token) = token else {
            return false;
        };
        let Some(resource) = self.resources.get_mut(&token) else {
            return false;
        };
        if !resource.resident {
            return false;
        }
        let queue_id = self.queue.id;
        let word_index = (queue_id >> 6) as usize;
        let bit = 1u64 << (queue_id & 0x3f);
        if resource.bitset.len() <= word_index {
            resource.bitset.resize(word_index + 1, 0);
        }
        if resource.bitset[word_index] & bit != 0 {
            return false;
        }
        resource.bitset[word_index] |= bit;
        if self.queue.capacity == 0 || self.queue.items.len() >= self.queue.capacity as usize {
            let new_capacity = if self.queue.capacity == 0 {
                WMO_RENDERER_RESOURCE_QUEUE_DEFAULT
            } else {
                (self.queue.capacity as f32 * WMO_RENDERER_RESOURCE_QUEUE_GROWTH) as u32
            };
            self.queue.capacity = new_capacity;
            self.queue.grow_count = self.queue.grow_count.wrapping_add(1);
        }
        self.queue.items.push(token);
        true
    }

    /// Reproduce renderer vtable `+0x188` material bind dispatch.
    pub fn bind_material(
        &mut self,
        material: Option<&WmoRendererMaterialResource>,
        sub_index: u8,
    ) -> Option<WmoRendererMaterialBindCommand> {
        if !self.enabled || !self.device_present {
            return None;
        }
        let material = material?;
        let command_code = if sub_index == 1 {
            WMO_RENDERER_MATERIAL_ID_SUBINDEX_ONE
        } else {
            WMO_RENDERER_MATERIAL_ID_DEFAULT
        };
        let address = material
            .object
            .base
            .wrapping_add(u64::from(material.object.offset));
        let command = WmoRendererMaterialBindCommand {
            slot: WMO_RENDERER_COMMAND_BIND_SLOT,
            address,
            material_id: material.id,
            sub_index,
            command_code,
        };
        self.queue_optional_resource(material.object.optional_resource);
        Some(command)
    }

    /// Reproduce renderer vtable `+0x180` model submit dispatch.
    pub fn submit_models(
        &mut self,
        mode: u32,
        descriptors: &[WmoRendererSubmitDescriptor],
    ) -> Option<WmoRendererSubmitCommand> {
        if !self.enabled || !self.device_present {
            return None;
        }
        let mut records = Vec::new();
        for descriptor in descriptors {
            let Some(object) = descriptor.object else {
                break;
            };
            let offset = object.offset.wrapping_add(descriptor.reserved);
            records.push(WmoRendererSubmitRecord {
                address: object.model_data_base.wrapping_add(u64::from(offset)),
                handle_state: descriptor.handle_state,
                model_word: descriptor.model_word,
            });
            self.queue_optional_resource(object.optional_resource);
        }
        Some(WmoRendererSubmitCommand {
            slot: WMO_RENDERER_COMMAND_SUBMIT_SLOT,
            mode,
            count: records.len() as u32,
            records,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_material_with_subindex_codes_and_optional_queue() {
        let material = WmoRendererMaterialResource {
            id: 0x1122_3344,
            object: WmoRendererMaterialObject {
                base: 0x1000,
                offset: 0x20,
                optional_resource: Some(0xabc),
            },
        };
        let mut state = WmoRendererDispatchState::new(true, true, 3, 4, [(0xabc, true)]);
        let command = state.bind_material(Some(&material), 1).expect("bind");
        assert_eq!(command.slot, 0x158);
        assert_eq!(command.address, 0x1020);
        assert_eq!(command.material_id, 0x1122_3344);
        assert_eq!(command.command_code, 0x39);
        assert_eq!(state.queue.items, vec![0xabc]);
        assert_eq!(state.queue.capacity, 4);
        assert_eq!(state.queue.grow_count, 0);
        assert_eq!(state.resources[&0xabc].bitset, vec![1 << 3]);
        let second = state.bind_material(Some(&material), 2).expect("bind2");
        assert_eq!(second.command_code, 0x2a);
        assert_eq!(second.sub_index, 2);
        assert_eq!(state.queue.items, vec![0xabc]);
        assert_eq!(state.bind_material(None, 0), None);
        assert_eq!(
            state.submit_models(0, &[]).map(|command| command.count),
            Some(0)
        );
        let mut disabled = WmoRendererDispatchState::default();
        assert_eq!(disabled.bind_material(Some(&material), 1), None);
        assert_eq!(disabled.submit_models(0, &[]), None);
    }

    #[test]
    fn submits_records_until_null_and_grows_resource_queue() {
        let descriptors = [
            WmoRendererSubmitDescriptor {
                object: Some(WmoRendererSubmitObject {
                    model_data_base: 0x5000,
                    offset: 0x14,
                    optional_resource: Some(0xabc),
                }),
                model_word: 7,
                reserved: 4,
                handle_state: 0x99,
            },
            WmoRendererSubmitDescriptor {
                object: Some(WmoRendererSubmitObject {
                    model_data_base: 0x8000,
                    offset: 0,
                    optional_resource: None,
                }),
                model_word: 8,
                reserved: 0,
                handle_state: 0xaa,
            },
            WmoRendererSubmitDescriptor {
                object: None,
                model_word: 9,
                reserved: 0,
                handle_state: 0xbb,
            },
            WmoRendererSubmitDescriptor {
                object: Some(WmoRendererSubmitObject {
                    model_data_base: 0x9000,
                    offset: 0,
                    optional_resource: None,
                }),
                model_word: 10,
                reserved: 0,
                handle_state: 0xcc,
            },
        ];
        let mut state = WmoRendererDispatchState::new(true, true, 0x81, 0, [(0xabc, true)]);
        let command = state.submit_models(0, &descriptors).expect("submit");
        assert_eq!(command.slot, 0x160);
        assert_eq!(command.mode, 0);
        assert_eq!(command.count, 2);
        assert_eq!(
            command.records,
            vec![
                WmoRendererSubmitRecord {
                    address: 0x5018,
                    handle_state: 0x99,
                    model_word: 7,
                },
                WmoRendererSubmitRecord {
                    address: 0x8000,
                    handle_state: 0xaa,
                    model_word: 8,
                },
            ]
        );
        assert_eq!(state.queue.items, vec![0xabc]);
        assert_eq!(state.queue.capacity, 0x1000);
        assert_eq!(state.queue.grow_count, 1);
        assert_eq!(state.resources[&0xabc].bitset, vec![0, 0, 1 << 1]);
        // Queue growth from a non-zero small capacity uses trunc(capacity*1.5).
        let mut grow = WmoRendererDispatchState::new(true, true, 2, 2, [(9, true)]);
        grow.queue.items = vec![100, 101];
        grow.queue_optional_resource(Some(9));
        assert_eq!(grow.queue.capacity, 3);
        assert_eq!(grow.queue.items, vec![100, 101, 9]);
        assert_eq!(grow.queue.grow_count, 1);
    }

    #[test]
    fn palette_geometry_slots_and_batch_draw_gate() {
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, []);
        assert_eq!(
            state
                .acquire_palette(
                    0,
                    1,
                    0x80,
                    Some(&WmoRendererPaletteAllocation {
                        data: 0x1234_5678,
                        count: 0x20,
                    })
                )
                .slot,
            Some(WmoRendererPaletteSlot {
                data: 0x1234_5678,
                count: 0x20,
                limit: 0x80,
            })
        );
        let commit = state.commit_palette(0, 1);
        assert!(commit.bit_set);
        assert!(commit.slot_present);
        assert_eq!(state.palette_masks_a[&0], 2);
        assert_eq!(state.palette_masks_b[&0], 2);
        let missing = state.commit_palette(0, 2);
        assert!(!missing.bit_set);
        assert!(!missing.slot_present);
        let mut disabled = WmoRendererDispatchState::default();
        assert!(disabled.commit_palette(0, 3).bit_set);
        assert_eq!(disabled.palette_masks_a[&0], 8);
        assert_eq!(
            state.dispatch_batch_draw(true, 7, 1, 0x99, 0, 0, 0),
            Some(WmoRendererBatchDrawCommand {
                slot: 0x68,
                batch_word: 7,
                arg_r8: 1,
                batch_dword: 0x99,
                stack_arg_5: 0,
                stack_arg_6: 0,
                byte_arg_7: 0,
            })
        );
        assert_eq!(state.dispatch_batch_draw(false, 7, 1, 0x99, 0, 0, 0), None);
    }

    #[test]
    fn batch_gate_and_full_dispatch_internals() {
        let object = WmoRendererBatchGateObject {
            kind: 1,
            state: 1,
            payload: Some(0x1234_5678_9abc_def0),
            table_index: 1,
        };
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, []);
        state.gate_object = Some(object);
        state.device_pending_commands = 2;
        state.batch_block_index = 5;
        assert!(state.batch_gate());
        assert_eq!(state.failure_flags, 0);
        let outcome = state.dispatch_batch_draw_full(0x1234_5678, 3, 0xaa, 1, 2, 7);
        assert!(outcome.gate_passed);
        assert_eq!(outcome.table_index, 1);
        assert_eq!(outcome.subtrahend, 0);
        assert_eq!(outcome.divisor, 2);
        assert_eq!(outcome.quotient, 0x091a_2b3c);
        assert_eq!(outcome.delta, 0x1b4e_81b4);
        assert_eq!(outcome.accumulator, 0x1b4e_81b4);
        assert_eq!(outcome.block_bit, 1 << 5);
        assert_eq!(outcome.block_bits, 1 << 5);
        assert!(outcome.flush_called);
        assert!(outcome.prepare_called);
        assert_eq!(outcome.flush_calls, 1);
        assert_eq!(outcome.prepare_calls, 1);
        assert!(outcome.tls_guard_cleared);
        assert_eq!(
            outcome.command,
            Some(WmoRendererBatchDrawCommand {
                slot: 0x68,
                batch_word: 0x1234_5678,
                arg_r8: 3,
                batch_dword: 0xaa,
                stack_arg_5: 1,
                stack_arg_6: 2,
                byte_arg_7: 7,
            })
        );
        // Payload mask is 48-bit; high bits alone fail the gate and set flag bit 1.
        let mut masked = WmoRendererDispatchState::new(true, true, 0, 0, []);
        masked.gate_object = Some(WmoRendererBatchGateObject {
            payload: Some(0xffff_0000_0000_0000),
            ..object
        });
        assert!(!masked.batch_gate());
        assert_eq!(masked.failure_flags, 1);
        let failed = masked.dispatch_batch_draw_full(9, 1, 0, 0, 0, 0);
        assert!(!failed.gate_passed);
        assert_eq!(failed.command, None);
        assert_eq!(failed.accumulator, 0);
        // State 2, missing object, zero payload, and disabled global flag all fail.
        for bad in [
            WmoRendererBatchGateObject { state: 2, ..object },
            WmoRendererBatchGateObject { state: 0, ..object },
            WmoRendererBatchGateObject {
                payload: None,
                ..object
            },
            WmoRendererBatchGateObject {
                payload: Some(0),
                ..object
            },
        ] {
            let mut s = WmoRendererDispatchState::new(true, true, 0, 0, []);
            s.gate_object = Some(bad);
            assert!(!s.batch_gate());
            assert_eq!(s.failure_flags, 1);
        }
        let mut disabled = WmoRendererDispatchState::new(false, true, 0, 0, []);
        disabled.gate_object = Some(object);
        assert!(!disabled.batch_gate());
        assert_eq!(disabled.failure_flags, 1);
        // Zero divisor models the #DE path without updating state.
        let mut zero_div = WmoRendererDispatchState::new(true, true, 0, 0, []);
        zero_div.gate_object = Some(WmoRendererBatchGateObject {
            table_index: 5,
            ..object
        });
        let fault = zero_div.dispatch_batch_draw_full(10, 2, 0, 0, 0, 0);
        assert!(fault.gate_passed);
        assert!(fault.divide_by_zero);
        assert_eq!(fault.command, None);
        assert_eq!(zero_div.batch_accumulator, 0);
        assert_eq!(zero_div.device_prepare_calls, 0);
    }
}
