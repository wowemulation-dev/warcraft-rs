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
/// Device pending-command array pointer offset (`+0x48`).
pub const WMO_RENDERER_DEVICE_PENDING_ARRAY_OFFSET: usize = 0x48;
/// Device pending-command count offset (`+0x50`).
pub const WMO_RENDERER_DEVICE_PENDING_COUNT_OFFSET: usize = 0x50;
/// Device flush function (`0x1434de7d0`).
pub const WMO_RENDERER_DEVICE_FLUSH_ADDRESS: usize = 0x1434_de7d0;
/// Device pending entry stride (`0x18` bytes).
pub const WMO_RENDERER_FLUSH_ENTRY_SIZE: usize = 0x18;
/// Device flush output record size (`0x20` bytes).
pub const WMO_RENDERER_FLUSH_RECORD_SIZE: usize = 0x20;
/// Command-list flush slot (`+0xd0`) receiving `{count, records}`.
pub const WMO_RENDERER_COMMAND_FLUSH_SLOT: usize = 0xd0;
/// Mask selector helper (`0x1434c1a30`).
pub const WMO_RENDERER_FLUSH_SELECTOR_HELPER: usize = 0x1434_c1a30;
/// Flush type-to-opcode table base (`0x143fae5a0`).
pub const WMO_RENDERER_FLUSH_TYPE_TABLE_ADDRESS: usize = 0x143f_ae5a0;
/// Flush 256-entry lookup table base (`0x143fadeb0`).
pub const WMO_RENDERER_FLUSH_LOOKUP_TABLE_ADDRESS: usize = 0x143f_adeb0;
/// Flush context flags table base (`0x14401ccb0`).
pub const WMO_RENDERER_FLUSH_CONTEXT_FLAGS_ADDRESS: usize = 0x1440_1ccb0;
/// `ID3D12GraphicsCommandList::DrawInstanced` slot (`+0x60`).
pub const WMO_RENDERER_D3D12_DRAW_INSTANCED_SLOT: usize = 0x60;
/// `ID3D12GraphicsCommandList::DrawIndexedInstanced` slot (`+0x68`).
pub const WMO_RENDERER_D3D12_DRAW_INDEXED_INSTANCED_SLOT: usize = 0x68;
/// `ID3D12GraphicsCommandList::ResourceBarrier` slot (`+0xd0`).
pub const WMO_RENDERER_D3D12_RESOURCE_BARRIER_SLOT: usize = 0xd0;
/// `ID3D12GraphicsCommandList::IASetIndexBuffer` slot (`+0x158`).
pub const WMO_RENDERER_D3D12_SET_INDEX_BUFFER_SLOT: usize = 0x158;
/// `ID3D12GraphicsCommandList::IASetVertexBuffers` slot (`+0x160`).
pub const WMO_RENDERER_D3D12_SET_VERTEX_BUFFERS_SLOT: usize = 0x160;
/// `ID3D12GraphicsCommandList::SetDescriptorHeaps` slot (`+0xe0`).
pub const WMO_RENDERER_D3D12_SET_DESCRIPTOR_HEAPS_SLOT: usize = 0xe0;
/// `ID3D12Device::CopyDescriptors` slot (`+0xb8`).
pub const WMO_RENDERER_D3D12_COPY_DESCRIPTORS_SLOT: usize = 0xb8;
/// `ID3D12GraphicsCommandList::SetGraphicsRootDescriptorTable`
/// slot (`+0x100`).
pub const WMO_RENDERER_D3D12_SET_ROOT_DESCRIPTOR_TABLE_SLOT: usize = 0x100;
/// `ID3D12GraphicsCommandList::ExecuteIndirect` slot (`+0x1d8`).
pub const WMO_RENDERER_D3D12_EXECUTE_INDIRECT_SLOT: usize = 0x1d8;
/// `ID3D12GraphicsCommandList5::RSSetShadingRateImage` slot (`+0x270`).
pub const WMO_RENDERER_D3D12_RSSET_SHADING_RATE_IMAGE_SLOT: usize = 0x270;
/// Main-object byte set to 1/0 by renderer slot `+0x198`.
pub const WMO_RENDERER_SHADING_RATE_ENABLE_OFFSET: usize = 0x25c5;
/// Renderer vtable slots `+0x170` default outputs and `+0x178` model
/// array vertex-buffer submit.
pub const WMO_RENDERER_SLOT_DEFAULT_OUTPUTS: usize = 0x170;
pub const WMO_RENDERER_SLOT_MODEL_ARRAY_SUBMIT: usize = 0x178;
/// Context command-signature selector offset used by renderer slot `+0x1b8`.
pub const WMO_RENDERER_INDIRECT_SIGNATURE_PRIMARY_OFFSET: usize = 0xe70;
/// Context command-signature selector offset used by renderer slot `+0x1c0`.
pub const WMO_RENDERER_INDIRECT_SIGNATURE_SECONDARY_OFFSET: usize = 0xe78;
/// Renderer vtable slot `+0x1b8` `ExecuteIndirect` primary signature path.
pub const WMO_RENDERER_SLOT_INDIRECT_PRIMARY: usize = 0x1b8;
/// Renderer vtable slot `+0x1c0` `ExecuteIndirect` secondary signature path.
pub const WMO_RENDERER_SLOT_INDIRECT_SECONDARY: usize = 0x1c0;
/// Renderer vtable slot `+0x1a0` two-byte frame state setter.
pub const WMO_RENDERER_SLOT_PAIR_BYTES: usize = 0x1a0;
/// Byte offsets written by renderer slot `+0x1a0` (interface-relative).
pub const WMO_RENDERER_PAIR_BYTE_OFFSET: usize = 0x582;
pub const WMO_RENDERER_PAIR_BYTE_HIGH_OFFSET: usize = 0x583;
/// State-registration query word/type emitted by indirect paths.
pub const WMO_RENDERER_INDIRECT_STATE_QUERY_WORD: u16 = 0x0404;
pub const WMO_RENDERER_INDIRECT_STATE_TYPE: u8 = 4;
pub const WMO_RENDERER_INDIRECT_STATE_DWORD: u32 = 0xffff_ffff;
/// State-registration query words/types for slots `+0x190` and `+0x198`.
pub const WMO_RENDERER_INDEX_STATE_QUERY_WORD: u16 = 0x0101;
pub const WMO_RENDERER_INDEX_STATE_TYPE: u8 = 1;
pub const WMO_RENDERER_SHADING_STATE_QUERY_WORD: u16 = 0x1515;
pub const WMO_RENDERER_SHADING_STATE_TYPE: u8 = 0x15;
/// Fixed state-record fields emitted by `0x1434d6610` and
/// `0x1434d63b0` for slot `+0x198`.
pub const WMO_RENDERER_SHADING_RESOURCE_RECORD_BYTE10: u8 = 0x0c;
pub const WMO_RENDERER_SHADING_RESOURCE_RECORD_BYTE11: u8 = 0x80;
pub const WMO_RENDERER_SHADING_RESOURCE_RECORD_BYTE12: u8 = 0x80;
pub const WMO_RENDERER_SHADING_ENTRY_RECORD_BYTE10: u8 = 4;
/// State-registration query word/type for slot `+0x178`.
pub const WMO_RENDERER_MODEL_ARRAY_STATE_QUERY_WORD: u16 = 0x0202;
pub const WMO_RENDERER_MODEL_ARRAY_STATE_TYPE: u8 = 2;
/// Constant 32-bit outputs written by slot `+0x170` in argument order.
pub const WMO_RENDERER_DEFAULT_OUTPUT_ZERO: u32 = 0;
pub const WMO_RENDERER_DEFAULT_OUTPUT_ONE: u32 = 0x3f80_0000;
/// Renderer vtable slots `+0x140` and `+0x148`: device state-table record
/// emitters into `device+0x40` via `0x1434ec9d0`.
pub const WMO_RENDERER_SLOT_DEVICE_STATE_8003: usize = 0x140;
pub const WMO_RENDERER_SLOT_DEVICE_STATE_8007: usize = 0x148;
pub const WMO_RENDERER_DEVICE_STATE_8003_FN: usize = 0x1434_81a50;
pub const WMO_RENDERER_DEVICE_STATE_8007_FN: usize = 0x1434_81ac0;
pub const WMO_RENDERER_DEVICE_STATE_8003_BYTE10: u8 = 0x03;
pub const WMO_RENDERER_DEVICE_STATE_8007_BYTE10: u8 = 0x07;
pub const WMO_RENDERER_DEVICE_STATE_BYTE11: u8 = 0x80;
pub const WMO_RENDERER_DEVICE_STATE_BYTE12: u8 = 0x80;
/// Default renderer vtable stub slots `+0x150..+0x168` (`ret 0`).
pub const WMO_RENDERER_NOOP_SLOT_START: usize = 0x150;
pub const WMO_RENDERER_NOOP_SLOT_END: usize = 0x168;
pub const WMO_RENDERER_NOOP_THUNK: usize = 0x1401_e7050;
/// Device-wrapper queried command-list interfaces at offsets
/// `+0x68..+0x90`, with pinned IID bytes and last vtable slot.
pub const WMO_RENDERER_D3D12_INTERFACE_COUNT: usize = 6;
pub const WMO_RENDERER_D3D12_INTERFACE_OFFSETS: [usize; WMO_RENDERER_D3D12_INTERFACE_COUNT] =
    [0x68, 0x70, 0x78, 0x80, 0x88, 0x90];
/// Resource registry vtable slots: `+0x00` registers an existing
/// `ID3D12Resource*` (`0x1434cd320`), `+0x08` opens a shared handle
/// (`0x1434cd1c0`); both call the common registration body
/// `0x1434cfd40`.
pub const WMO_RENDERER_RESOURCE_VTABLE_ENTRY: usize = 0x1443_2ee28;
pub const WMO_RENDERER_RESOURCE_REGISTER_EXISTING_FN: usize = 0x1434_cd320;
pub const WMO_RENDERER_RESOURCE_OPEN_SHARED_FN: usize = 0x1434_cd1c0;
pub const WMO_RENDERER_RESOURCE_REGISTER_FN: usize = 0x1434_cfd40;
pub const WMO_RENDERER_RESOURCE_FORMAT_CODE_FN: usize = 0x1434_9a290;
pub const WMO_RENDERER_RESOURCE_IID_ADDRESS: usize = 0x1443_20490;
pub const WMO_RENDERER_RESOURCE_IID: [u8; 16] = [
    0xbe, 0x42, 0x64, 0x69, 0x2e, 0xa7, 0x59, 0x40, 0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad,
];
/// `ID3D12Device::OpenSharedHandle` slot (`+0x100`).
pub const WMO_RENDERER_D3D12_OPEN_SHARED_HANDLE_SLOT: usize = 0x100;
/// `ID3D12Device::GetResourceAllocationInfo` slot (`+0xc8`).
pub const WMO_RENDERER_D3D12_GET_RESOURCE_ALLOCATION_INFO_SLOT: usize = 0xc8;
/// `ID3D12Device::GetDeviceRemovedReason` slot (`+0x128`).
pub const WMO_RENDERER_D3D12_GET_DEVICE_REMOVED_REASON_SLOT: usize = 0x128;
/// `ID3D12Resource::GetDesc` slot (`+0x50`).
pub const WMO_RENDERER_D3D12_RESOURCE_GET_DESC_SLOT: usize = 0x50;
/// `ID3D12Device*` pointer offset in the resource manager (`+0x88`).
pub const WMO_RENDERER_RESOURCE_MANAGER_DEVICE_OFFSET: usize = 0x88;
/// Resource allocation registry base offset (`+0x788`).
pub const WMO_RENDERER_RESOURCE_REGISTRY_OFFSET: usize = 0x788;
/// Resource entry size (`0x68` bytes).
pub const WMO_RENDERER_RESOURCE_ENTRY_SIZE: usize = 0x68;
pub const WMO_RENDERER_RESOURCE_ENTRY_COM_OFFSET: usize = 0x00;
pub const WMO_RENDERER_RESOURCE_ENTRY_WIDTH_OFFSET: usize = 0x10;
pub const WMO_RENDERER_RESOURCE_ENTRY_HEIGHT_OFFSET: usize = 0x12;
pub const WMO_RENDERER_RESOURCE_ENTRY_PACKED_OFFSET: usize = 0x14;
pub const WMO_RENDERER_RESOURCE_ENTRY_FLAGS_OFFSET: usize = 0x18;
pub const WMO_RENDERER_RESOURCE_ENTRY_NODE_OFFSET: usize = 0x20;
pub const WMO_RENDERER_RESOURCE_ENTRY_ALLOCATION_SIZE_OFFSET: usize = 0x30;
pub const WMO_RENDERER_RESOURCE_ENTRY_LIST_OFFSET: usize = 0x50;
pub const WMO_RENDERER_RESOURCE_ENTRY_NODE_SELF_OFFSET: usize = 0x60;
pub const WMO_RENDERER_RESOURCE_REGISTRY_LIST0_OFFSET: usize = 0x100;
pub const WMO_RENDERER_RESOURCE_REGISTRY_LIST1_OFFSET: usize = 0x110;
pub const WMO_RENDERER_RESOURCE_REGISTRY_COUNT0_OFFSET: usize = 0x120;
pub const WMO_RENDERER_RESOURCE_REGISTRY_COUNT1_OFFSET: usize = 0x124;
pub const WMO_RENDERER_RESOURCE_REGISTRY_BYTES_OFFSET: usize = 0x128;
pub const WMO_RENDERER_RESOURCE_REGISTRY_LOCK_OFFSET: usize = 0x130;
/// Highest DXGI format index accepted by the format-code helper.
pub const WMO_RENDERER_RESOURCE_FORMAT_MAX: u32 = 0x73;
/// Pinned DXGI format to engine format-code table (`0x14349a290`).
pub const WMO_RENDERER_RESOURCE_FORMAT_CODES: [u8; 0x74] = [
    0x00, 0x00, 0x38, 0x36, 0x37, 0x00, 0x35, 0x33, 0x34, 0x00, 0x32, 0x2e, 0x30, 0x2f, 0x31, 0x00,
    0x2d, 0x2b, 0x2c, 0x00, 0x87, 0x00, 0x00, 0x00, 0x26, 0x27, 0x29, 0x00, 0x1f, 0x20, 0x22, 0x21,
    0x23, 0x00, 0x1e, 0x1a, 0x1c, 0x1b, 0x1d, 0x00, 0x84, 0x19, 0x17, 0x18, 0x00, 0x86, 0x00, 0x00,
    0x00, 0x0c, 0x0f, 0x0e, 0x10, 0x00, 0x0b, 0x83, 0x07, 0x09, 0x08, 0x0a, 0x00, 0x01, 0x04, 0x03,
    0x05, 0x06, 0x00, 0x2a, 0x00, 0x00, 0x00, 0x39, 0x3a, 0x00, 0x3b, 0x3c, 0x00, 0x3d, 0x3e, 0x00,
    0x3f, 0x40, 0x00, 0x41, 0x42, 0x14, 0x16, 0x24, 0x00, 0x00, 0x00, 0x25, 0x00, 0x00, 0x00, 0x44,
    0x43, 0x00, 0x45, 0x46, 0x00, 0x00, 0x00, 0x88, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x12,
];
/// First surrogate handle assigned to a typed resource entry.
pub const WMO_RENDERER_RESOURCE_HANDLE_BASE: u64 = 0x1000;
/// `GetResourceAllocationInfo` query uses first subresource `0`.
pub const WMO_RENDERER_RESOURCE_ALLOCATION_FIRST_SUBRESOURCE: u32 = 0;
/// `GetResourceAllocationInfo` query uses one subresource.
pub const WMO_RENDERER_RESOURCE_ALLOCATION_NUM_SUBRESOURCES: u32 = 1;
/// HRESULT values classified by `0x1434cd1c0`.
pub const WMO_RENDERER_HRESULT_DEVICE_REMOVED: i32 = 0x887a_0005u32 as i32;
pub const WMO_RENDERER_HRESULT_DEVICE_HUNG: i32 = 0x887a_0006u32 as i32;
pub const WMO_RENDERER_HRESULT_DEVICE_RESET: i32 = 0x887a_0007u32 as i32;
pub const WMO_RENDERER_HRESULT_DRIVER_INTERNAL_ERROR: i32 = 0x887a_0020u32 as i32;
pub const WMO_RENDERER_HRESULT_INVALID_CALL: i32 = 0x887a_0001u32 as i32;
pub const WMO_RENDERER_HRESULT_OUT_OF_MEMORY: i32 = 0x8007_000eu32 as i32;
pub const WMO_RENDERER_HRESULT_FAIL: i32 = 0x8000_4005u32 as i32;
pub const WMO_RENDERER_HRESULT_ACCESS_DENIED: i32 = 0x8007_0005u32 as i32;
/// Result codes written by `0x1434cd1c0` error classification.
pub const WMO_RENDERER_RESOURCE_CODE_OK_400: u16 = 0x400;
pub const WMO_RENDERER_RESOURCE_CODE_FAIL: u16 = 0x401;
pub const WMO_RENDERER_RESOURCE_CODE_OUT_OF_MEMORY: u16 = 0x402;
pub const WMO_RENDERER_RESOURCE_CODE_DEVICE_LOST: u16 = 0x403;
/// Placed-resource wrapper vtable entry and function.
pub const WMO_RENDERER_RESOURCE_PLACED_VTABLE_ENTRY: usize = 0x1443_2ee18;
pub const WMO_RENDERER_RESOURCE_PLACED_FN: usize = 0x1434_cd400;
/// Companion resource registration vtable entry and wrapper/body.
pub const WMO_RENDERER_RESOURCE_COMPANION_VTABLE_ENTRY: usize = 0x1443_2ee20;
pub const WMO_RENDERER_RESOURCE_COMPANION_FN: usize = 0x1434_cd340;
pub const WMO_RENDERER_RESOURCE_COMPANION_BODY_FN: usize = 0x1434_cffd0;
/// `ID3D12Device::CreateCommittedResource` (`+0xd8`) and
/// `CreateReservedResource` (`+0xf0`).
pub const WMO_RENDERER_D3D12_CREATE_COMMITTED_RESOURCE_SLOT: usize = 0xd8;
pub const WMO_RENDERER_D3D12_CREATE_RESERVED_RESOURCE_SLOT: usize = 0xf0;
/// Optional view registration slot +0x170 and manager fields.
pub const WMO_RENDERER_COMPANION_VIEW_SLOT: usize = 0x170;
pub const WMO_RENDERER_COMPANION_VIEW_OBJECT_OFFSET: usize = 0x90;
pub const WMO_RENDERER_COMPANION_HEAP_FLAG_FIELD_OFFSET: usize = 0xc0;
pub const WMO_RENDERER_COMPANION_VECTOR8_GROW_FN: usize = 0x1434_e29b0;
pub const WMO_RENDERER_COMPANION_VECTOR4_GROW_FN: usize = 0x1434_e6750;
pub const WMO_RENDERER_COMPANION_VIEW_TABLE_ADDRESS: usize = 0x143f_ae720;
pub const WMO_RENDERER_COMPANION_VIEW_TABLE_LEN: usize = 9;
pub const WMO_RENDERER_COMPANION_VIEW_TABLE: [u32; 9] = [
    0x2800_0000,
    0x5000_0000,
    0x7800_0000,
    0xa001_0000,
    0xc800_0000,
    0,
    1,
    2,
    4,
];
pub const WMO_RENDERER_D3D12_HEAP_TYPE_DEFAULT: u32 = 1;
pub const WMO_RENDERER_D3D12_HEAP_FLAG_SHARED: u32 = 1;
pub const WMO_RENDERER_D3D12_HEAP_FLAG_CREATE_NOT_ZEROED: u32 = 0x1000;
/// Descriptor pack helper `0x1434a58f0` and converter `0x1434c1880`.
pub const WMO_RENDERER_PLACED_PACK_FN: usize = 0x1434_a58f0;
pub const WMO_RENDERER_PLACED_CONVERT_FN: usize = 0x1434_c1880;
/// `ID3D12Device::CreatePlacedResource` slot (`+0xe8`).
pub const WMO_RENDERER_D3D12_CREATE_PLACED_RESOURCE_SLOT: usize = 0xe8;
/// Layout tables at `0x143faddb0` (selector non-zero, 26 entries) and
/// `0x143faddb8` (selector zero, 24 entries overlapping entries 2..25).
pub const WMO_RENDERER_PLACED_LAYOUT_TABLE_ADDRESS: usize = 0x143f_addb0;
pub const WMO_RENDERER_PLACED_LAYOUT_TABLE0_ADDRESS: usize = 0x143f_addb8;
pub const WMO_RENDERER_PLACED_LAYOUT_TABLE1_LEN: usize = 26;
pub const WMO_RENDERER_PLACED_LAYOUT_TABLE0_LEN: usize = 24;
/// DXGI format tables for placed conversion: default (`0x143fad800`),
/// depth/byte-3c selected (`0x143fad5d0`), and clear value
/// (`0x143fae360`, identical to the default table for 0..=0x88).
pub const WMO_RENDERER_PLACED_FORMAT_TABLE_DEFAULT_ADDRESS: usize = 0x143f_ad800;
pub const WMO_RENDERER_PLACED_FORMAT_TABLE_SELECTED_ADDRESS: usize = 0x143f_ad5d0;
pub const WMO_RENDERER_PLACED_FORMAT_TABLE_CLEAR_ADDRESS: usize = 0x143f_ae360;
pub const WMO_RENDERER_PLACED_FORMAT_TABLE_LEN: usize = 0x89;
pub const WMO_RENDERER_PLACED_LAYOUT_TABLE: [u32; 26] = [
    0x02, 0x03, 0x00, 0x01, 0x01, 0x02, 0x02, 0x03, 0x03, 0x04, 0x01, 0x02, 0x03, 0x00, 0x01, 0x02,
    0x03, 0x04, 0x05, 0x00, 0x03, 0x00, 0x01, 0x02, 0x00, 0x01,
];
pub const WMO_RENDERER_PLACED_FORMAT_TABLE_DEFAULT: [u32; 0x89] = [
    0x00, 0x3d, 0x00, 0x3f, 0x3e, 0x40, 0x41, 0x38, 0x3a, 0x39, 0x3b, 0x36, 0x31, 0x00, 0x33, 0x32,
    0x34, 0x00, 0x73, 0x00, 0x55, 0x00, 0x56, 0x2a, 0x2b, 0x29, 0x23, 0x25, 0x24, 0x26, 0x22, 0x1c,
    0x1d, 0x1f, 0x1e, 0x20, 0x57, 0x5b, 0x18, 0x19, 0x00, 0x1a, 0x43, 0x11, 0x12, 0x10, 0x0b, 0x0d,
    0x0c, 0x0e, 0x0a, 0x07, 0x08, 0x06, 0x03, 0x04, 0x02, 0x47, 0x48, 0x4a, 0x4b, 0x4d, 0x4e, 0x50,
    0x51, 0x53, 0x54, 0x60, 0x5f, 0x62, 0x63, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x37, 0x28, 0x2d, 0x2d, 0x14, 0x67,
];
pub const WMO_RENDERER_PLACED_FORMAT_TABLE_SELECTED: [u32; 0x89] = [
    0x00, 0x3c, 0x00, 0x3c, 0x3c, 0x3c, 0x00, 0x35, 0x35, 0x35, 0x35, 0x35, 0x30, 0x00, 0x30, 0x30,
    0x30, 0x00, 0x73, 0x00, 0x55, 0x00, 0x56, 0x27, 0x27, 0x27, 0x21, 0x21, 0x21, 0x21, 0x21, 0x1b,
    0x1b, 0x1b, 0x1b, 0x1b, 0x5a, 0x5a, 0x17, 0x17, 0x00, 0x1a, 0x43, 0x0f, 0x0f, 0x0f, 0x09, 0x09,
    0x09, 0x09, 0x09, 0x05, 0x05, 0x05, 0x01, 0x01, 0x01, 0x46, 0x46, 0x49, 0x49, 0x4c, 0x4c, 0x4f,
    0x4f, 0x52, 0x52, 0x5e, 0x5e, 0x61, 0x61, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x35, 0x27, 0x2c, 0x2c, 0x13, 0x00,
];
/// Pinned addresses for slots `+0x170`, `+0x178`, and `+0x190`/`+0x198`.
pub const WMO_RENDERER_DEFAULT_OUTPUTS: usize = 0x1433_8f60;
pub const WMO_RENDERER_MODEL_ARRAY_SUBMIT: usize = 0x1434_80f60;
pub const WMO_RENDERER_MODEL_ARRAY_SUBMIT_HELPER: usize = 0x1434_d86e0;
pub const WMO_RENDERER_INDEX_BIND_DIRECT: usize = 0x1434_80e10;
pub const WMO_RENDERER_SHADING_RATE_IMAGE: usize = 0x1434_7c840;
pub const WMO_RENDERER_SHADING_RATE_HELPER: usize = 0x1434_80e00;
/// Pinned addresses for the ExecuteIndirect wrappers/bodies and pair
/// byte setter.
pub const WMO_RENDERER_INDIRECT_PRIMARY: usize = 0x1434_7ca30;
pub const WMO_RENDERER_INDIRECT_SECONDARY: usize = 0x1434_7cc20;
pub const WMO_RENDERER_INDIRECT_WRAPPER_PRIMARY: usize = 0x1434_80ba0;
pub const WMO_RENDERER_INDIRECT_WRAPPER_SECONDARY: usize = 0x1434_80b80;
pub const WMO_RENDERER_PAIR_BYTES_FN: usize = 0x1434_80de0;
/// `ID3D12GraphicsCommandList::Close` slot (`+0x48`).
pub const WMO_RENDERER_D3D12_CLOSE_SLOT: usize = 0x48;
/// `ID3D12Device::CreateCommandList` slot (`+0x60`).
pub const WMO_RENDERER_D3D12_CREATE_COMMAND_LIST_SLOT: usize = 0x60;
/// `DXGI_FORMAT_R32_UINT` used for 32-bit index buffers.
pub const WMO_RENDERER_DXGI_FORMAT_R32_UINT: u32 = 42;
/// `DXGI_FORMAT_R16_UINT` used when sub-index is `1`.
pub const WMO_RENDERER_DXGI_FORMAT_R16_UINT: u32 = 57;
/// `D3D12_RESOURCE_STATE_COMMON`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_COMMON: u32 = 0;
/// `D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER: u32 = 0x1;
/// `D3D12_RESOURCE_STATE_INDEX_BUFFER`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_INDEX_BUFFER: u32 = 0x2;
/// `D3D12_RESOURCE_STATE_RENDER_TARGET`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_RENDER_TARGET: u32 = 0x4;
/// `D3D12_RESOURCE_STATE_UNORDERED_ACCESS`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_UNORDERED_ACCESS: u32 = 0x8;
/// `D3D12_RESOURCE_STATE_DEPTH_WRITE`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_DEPTH_WRITE: u32 = 0x10;
/// `D3D12_RESOURCE_STATE_DEPTH_READ`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_DEPTH_READ: u32 = 0x20;
/// `D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
/// `D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE: u32 = 0x80;
/// `D3D12_RESOURCE_STATE_COPY_DEST`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_COPY_DEST: u32 = 0x400;
/// `D3D12_RESOURCE_STATE_COPY_SOURCE`.
pub const WMO_RENDERER_D3D12_RESOURCE_STATE_COPY_SOURCE: u32 = 0x800;
/// `D3D12_RESOURCE_BARRIER_TYPE_TRANSITION`.
pub const WMO_RENDERER_D3D12_BARRIER_TYPE_TRANSITION: u32 = 0;
/// `D3D12_RESOURCE_BARRIER_TYPE_ALIASING`.
pub const WMO_RENDERER_D3D12_BARRIER_TYPE_ALIASING: u32 = 1;
/// `D3D12_RESOURCE_BARRIER_TYPE_UAV`.
pub const WMO_RENDERER_D3D12_BARRIER_TYPE_UAV: u32 = 2;
/// Device wrapper constructor (`0x1434e0020`).
pub const WMO_RENDERER_DEVICE_WRAPPER_CTOR: usize = 0x1434_e0020;
/// Device command-list initialization (`0x1434e04a0`).
pub const WMO_RENDERER_DEVICE_COMMAND_LIST_INIT: usize = 0x1434_e04a0;
/// Device wrapper factory (`0x1434c6450`).
pub const WMO_RENDERER_DEVICE_WRAPPER_FACTORY: usize = 0x1434_c6450;
/// Device wrapper size (`0x3e0` bytes).
pub const WMO_RENDERER_DEVICE_WRAPPER_SIZE: usize = 0x3e0;
/// Device wrapper parent pointer offset (`+0x28`).
pub const WMO_RENDERER_DEVICE_WRAPPER_PARENT_OFFSET: usize = 0x28;
/// Parent D3D12 device pointer offset (`+0x88`).
pub const WMO_RENDERER_PARENT_D3D12_DEVICE_OFFSET: usize = 0x88;
/// Parent command-allocator pointer offset (`+0x978`).
pub const WMO_RENDERER_PARENT_COMMAND_ALLOCATOR_OFFSET: usize = 0x978;
/// Descriptor queue flush/fence sync helpers (`0x1434e2360` /
/// `0x1434e2610`) and their command-queue/fence call slots.
pub const WMO_RENDERER_FENCE_PREPARE_FN: usize = 0x1434_e2360;
pub const WMO_RENDERER_FENCE_SYNC_FN: usize = 0x1434_e2610;
pub const WMO_RENDERER_FENCE_POOL_RELEASE_FN: usize = 0x1434_c29f0;
pub const WMO_RENDERER_QUEUE_SIGNAL_SLOT: usize = 0x70;
pub const WMO_RENDERER_FENCE_GET_COMPLETED_SLOT: usize = 0x40;
pub const WMO_RENDERER_FENCE_SET_EVENT_SLOT: usize = 0x48;
pub const WMO_RENDERER_FENCE_WAIT_TIMEOUT_INFINITE: u32 = 0xffff_ffff;
/// Fence sync object layout anchored at `[context+0x3d8]`.
pub const WMO_RENDERER_FENCE_CONTEXT_OFFSET: usize = 0x3d8;
pub const WMO_RENDERER_FENCE_RELEASE_POOL_OFFSET: usize = 0x998;
pub const WMO_RENDERER_FENCE_QUEUE_OFFSET: usize = 0x30;
pub const WMO_RENDERER_FENCE_OBJECT_OFFSET: usize = 0x40;
pub const WMO_RENDERER_FENCE_EVENT_OFFSET: usize = 0x48;
pub const WMO_RENDERER_FENCE_SEQUENCE_OFFSET: usize = 0x50;
pub const WMO_RENDERER_FENCE_CALLBACK_OFFSET: usize = 0xa0;
pub const WMO_RENDERER_FENCE_STATUS_HRESULT_OFFSET: usize = 0xa8;
pub const WMO_RENDERER_FENCE_STATUS_PAYLOAD_OFFSET: usize = 0xb0;
/// Standard PC `D3D12_DESCRIPTOR_HEAP_TYPE` descriptor byte size used
/// when a caller does not supply a runtime stride.
pub const WMO_RENDERER_DESCRIPTOR_OPAQUE_BYTES: u32 = 32;
/// Prepare-state source CPU-descriptor handle array at `P+0x50`
/// (qword handles indexed by source start).
pub const WMO_RENDERER_PREPARE_SOURCE_HANDLES_OFFSET: usize = 0x50;
pub const WMO_RENDERER_PREPARE_SOURCE_HANDLE_STRIDE: usize = 8;
/// Device descriptor-prepare function (`0x1434e2e00`).
pub const WMO_RENDERER_DEVICE_DESCRIPTOR_PREPARE: usize = 0x1434_e2e00;
/// Descriptor-ring commit helper (`0x1434c2830`).
pub const WMO_RENDERER_DESCRIPTOR_RING_COMMIT: usize = 0x1434_c2830;
/// Descriptor page allocator (`0x1434c25b0`).
pub const WMO_RENDERER_DESCRIPTOR_PAGE_ALLOC: usize = 0x1434_c25b0;
/// Descriptor pending-flush helper (`0x1434e36f0`).
pub const WMO_RENDERER_DESCRIPTOR_FLUSH_HELPER: usize = 0x1434_e36f0;
/// Prepare state active-mask offset (`+0x00` from `device+0xf8`).
pub const WMO_RENDERER_PREPARE_ACTIVE_MASK_OFFSET: usize = 0x00;
/// Prepare state pending-mask offset (`+0x08`).
pub const WMO_RENDERER_PREPARE_PENDING_MASK_OFFSET: usize = 0x08;
/// Prepare state first ring pointer offset (`+0x20`).
pub const WMO_RENDERER_PREPARE_RING0_POINTER_OFFSET: usize = 0x20;
/// Prepare state second ring pointer offset (`+0x28`).
pub const WMO_RENDERER_PREPARE_RING1_POINTER_OFFSET: usize = 0x28;
/// Prepare state metadata-array pointer offset (`+0x30`).
pub const WMO_RENDERER_PREPARE_ENTRIES_POINTER_OFFSET: usize = 0x30;
/// Prepare state first-ring mask offset (`+0x38`).
pub const WMO_RENDERER_PREPARE_RING0_MASK_OFFSET: usize = 0x38;
/// Prepare state second-ring mask offset (`+0x40`).
pub const WMO_RENDERER_PREPARE_RING1_MASK_OFFSET: usize = 0x40;
/// Prepare state control-flags offset (`+0x74`).
pub const WMO_RENDERER_PREPARE_FLAGS_OFFSET: usize = 0x74;
/// Prepare state count-table pointer offset (`+0x78`).
pub const WMO_RENDERER_PREPARE_COUNTS_POINTER_OFFSET: usize = 0x78;
/// Pinned type-to-opcode table for command types `0..12`.
pub const WMO_RENDERER_FLUSH_TYPE_TABLE: [u32; 13] = [0, 1, 2, 0, 0, 1, 2, 0, 0, 0, 0, 0, 0];
/// Pinned 256-entry lookup table indexed by pending byte fields.
pub const WMO_RENDERER_FLUSH_LOOKUP_TABLE: [u32; 256] = [
    0, 2, 1, 1, 512, 128, 64, 192, 2048, 193, 194, 195, 2755, 8, 1024, 256, 2, 3, 1, 1, 0, 1, 3, 2,
    1, 1, 2, 2, 2, 1, 1, 1, 2, 3, 2, 2, 2, 3, 2, 3, 2, 3, 2, 0, 0, 0, 2, 2, 2, 2, 2, 1, 3, 2, 1, 1,
    3, 3, 2, 2, 3, 2, 3, 2, 2, 2, 2, 2, 1, 1, 1, 3, 3, 3, 1, 1, 1, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
    3, 3, 3, 3, 3, 0, 0, 0, 0, 60, 0, 60, 60, 60, 0, 53, 53, 53, 53, 53, 48, 0, 48, 48, 48, 0, 115,
    0, 85, 0, 86, 39, 39, 39, 33, 33, 33, 33, 33, 27, 27, 27, 27, 27, 90, 90, 23, 23, 0, 26, 67,
    15, 15, 15, 9, 9, 9, 9, 9, 5, 5, 5, 1, 1, 1, 70, 70, 73, 73, 76, 76, 79, 79, 82, 82, 94, 94,
    97, 97, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
/// 256-bit predicate for `(context_flags[context] & 0x20) != 0`.
pub const WMO_RENDERER_FLUSH_CONTEXT_FLAG_20: [u64; 4] = [
    0x0000_0000_0000_0000,
    0x0000_0000_0000_0000,
    0x7ffb_fffe_7fef_f8f8,
    0xdf9f_fb7f_f9fe_fffa,
];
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

/// `D3D12_INDEX_BUFFER_VIEW` emitted to `IASetIndexBuffer` (`+0x158`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererIndexBufferView {
    pub buffer_location: u64,
    pub size_in_bytes: u32,
    pub format: u32,
}

/// `D3D12_VERTEX_BUFFER_VIEW` emitted to `IASetVertexBuffers` (`+0x160`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererVertexBufferView {
    pub buffer_location: u64,
    pub size_in_bytes: u32,
    pub stride_in_bytes: u32,
}

/// Typed `ID3D12GraphicsCommandList::DrawInstanced` (`+0x60`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererDrawInstanced {
    pub slot: usize,
    pub vertex_count_per_instance: u32,
    pub instance_count: u32,
    pub start_vertex_location: u32,
    pub start_instance_location: u32,
}

/// Typed `ID3D12GraphicsCommandList::ExecuteIndirect` (`+0x1d8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererExecuteIndirect {
    pub slot: usize,
    pub signature_offset: usize,
    pub command_signature: u64,
    pub max_command_count: u32,
    pub argument_buffer: u64,
    pub argument_buffer_offset: u32,
    pub count_buffer: u64,
    pub count_buffer_offset: u64,
    pub cleanup_token: Option<u64>,
    pub cleanup_queued: bool,
}

/// State-table entry updated by renderer slot `+0x190`/`+0x1b8`/`+0x1c0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererStateEntry {
    pub key: u64,
    pub word: u16,
    pub state: u8,
}

/// Typed state-registration update record passed to `0x1434ec9d0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererStateUpdate {
    pub query_word: u16,
    pub desired_state: u8,
    pub key: u64,
    pub entry_created: bool,
    pub previous_state: u8,
    pub update_emitted: bool,
    pub record_byte10: u8,
    pub record_dword14: u32,
}

/// Typed result of renderer vtable `+0x1b8`/`+0x1c0` indirect paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererIndirectOutcome {
    pub gate_passed: bool,
    pub failure_flags: u8,
    pub block_bit: u32,
    pub block_bits: u32,
    pub trace_arg: u8,
    pub flush_called: bool,
    pub prepare_called: bool,
    pub flush_calls: u32,
    pub prepare_calls: u32,
    pub tls_guard_cleared: bool,
    pub state_update: Option<WmoRendererStateUpdate>,
    pub execute: Option<WmoRendererExecuteIndirect>,
}

/// Result of renderer vtable `+0x1a0` pair-byte setter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererPairBytesOutcome {
    pub updated: bool,
    pub bytes: [u8; 2],
}

/// One 24-byte state-table record passed to `0x1434ec9d0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererStateRecord {
    pub key: u64,
    pub qword8: u64,
    pub byte10: u8,
    pub byte11: u8,
    pub byte12: u8,
    pub dword14: u32,
}

/// One queried D3D12 command-list interface stored in the device wrapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererD3d12Interface {
    pub wrapper_offset: usize,
    pub name: &'static str,
    pub iid: [u8; 16],
    pub last_vtable_slot: usize,
}

/// Pinned device-wrapper command-list interface query map (`+0x68..+0x90`).
pub const WMO_RENDERER_D3D12_INTERFACES: [WmoRendererD3d12Interface;
    WMO_RENDERER_D3D12_INTERFACE_COUNT] = [
    WmoRendererD3d12Interface {
        wrapper_offset: 0x68,
        name: "ID3D12GraphicsCommandList1",
        iid: [
            0xfb, 0x03, 0x31, 0x55, 0xe7, 0x1f, 0x57, 0x45, 0xbb, 0x38, 0x94, 0x6d, 0x7d, 0x0e,
            0x7c, 0xa7,
        ],
        last_vtable_slot: 0x208,
    },
    WmoRendererD3d12Interface {
        wrapper_offset: 0x70,
        name: "ID3D12GraphicsCommandList2",
        iid: [
            0x85, 0xe5, 0xc3, 0x38, 0x17, 0xff, 0x2c, 0x41, 0x91, 0x50, 0x4f, 0xc6, 0xf9, 0xd7,
            0x2a, 0x28,
        ],
        last_vtable_slot: 0x210,
    },
    WmoRendererD3d12Interface {
        wrapper_offset: 0x78,
        name: "ID3D12GraphicsCommandList3",
        iid: [
            0xa7, 0x83, 0xda, 0x6f, 0x4c, 0xb8, 0x38, 0x4e, 0x9a, 0xc8, 0xc7, 0xbd, 0x22, 0x01,
            0x6b, 0x3d,
        ],
        last_vtable_slot: 0x218,
    },
    WmoRendererD3d12Interface {
        wrapper_offset: 0x80,
        name: "ID3D12GraphicsCommandList4",
        iid: [
            0x8e, 0x31, 0x54, 0x87, 0xa9, 0xd3, 0x41, 0x45, 0x98, 0xcf, 0x64, 0x5b, 0x50, 0xdc,
            0x48, 0x74,
        ],
        last_vtable_slot: 0x260,
    },
    WmoRendererD3d12Interface {
        wrapper_offset: 0x88,
        name: "ID3D12GraphicsCommandList5",
        iid: [
            0x59, 0x08, 0x05, 0x55, 0x24, 0x40, 0x4c, 0x47, 0x87, 0xf5, 0x64, 0x72, 0xea, 0xee,
            0x44, 0xea,
        ],
        last_vtable_slot: 0x270,
    },
    WmoRendererD3d12Interface {
        wrapper_offset: 0x90,
        name: "ID3D12GraphicsCommandList6",
        iid: [
            0x90, 0x78, 0x82, 0xc3, 0x48, 0xe5, 0xfa, 0x4c, 0x96, 0xcf, 0x56, 0x89, 0xa9, 0x37,
            0x0f, 0x80,
        ],
        last_vtable_slot: 0x278,
    },
];

/// `D3D12_RESOURCE_DESC` fields consumed by resource registration
/// `0x1434cfd40`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererResourceDesc {
    pub dimension: u32,
    pub width: u64,
    pub height: u32,
    pub depth_or_array_size: u16,
    pub mip_levels: u16,
    pub format: u32,
    pub sample_count: u32,
    pub flags: u32,
}

/// Compact resource key packed into an entry at offsets `+0x10..+0x18`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererPackedResourceDesc {
    pub width_m1: u16,
    pub height_m1: u16,
    pub packed: u32,
    pub format_code: u8,
    pub flags_mask: u32,
}

/// Registered internal resource handle entry (`0x68` bytes in the client).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererResourceEntry {
    pub handle: u64,
    pub com_resource: u64,
    pub width_m1: u16,
    pub height_m1: u16,
    pub packed_desc: u32,
    pub format_code: u8,
    pub flags_mask: u32,
    pub allocation_size: u64,
    pub list_index: u8,
    pub layout_index: u8,
    pub heap_pointer: u64,
}

/// Why a resource registration request was rejected before insertion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoRendererResourceFailure {
    NullResource,
    UnsupportedDimension(u32),
    UnsupportedDimensionCode(u8),
    UnsupportedFormatCode(u8),
    UnsupportedLayoutIndex(u8),
    UnsupportedViewIndex(u8),
}

/// Typed outcome of resource registration `0x1434cfd40`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoRendererResourceRegisterOutcome {
    pub function: usize,
    pub registered: bool,
    pub handle: Option<u64>,
    pub entry: Option<WmoRendererResourceEntry>,
    pub addref_retained: bool,
    pub get_desc_slot: usize,
    pub allocation_info_slot: usize,
    pub allocation_first_subresource: u32,
    pub allocation_num_subresources: u32,
    pub failure: Option<WmoRendererResourceFailure>,
}

/// Typed outcome of shared-handle open `0x1434cd1c0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoRendererResourceOpenOutcome {
    pub function: usize,
    pub result_code: u16,
    pub hresult: i32,
    pub shared_handle: u64,
    pub handle: Option<u64>,
    pub entry: Option<WmoRendererResourceEntry>,
    pub open_handle_slot: usize,
    pub device_removed_reason_queried: bool,
    pub device_removed_reason: Option<i32>,
    pub release_opened_called: bool,
    pub registration: Option<WmoRendererResourceRegisterOutcome>,
}

/// Game-side resource description consumed by placed-resource wrapper
/// `0x1434cd400` and conversion helpers `0x1434a58f0`/`0x1434c1880`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererGameResourceDesc {
    pub dimension_code: u8,
    pub byte_1: u8,
    pub flags: u32,
    pub format_code: u8,
    /// Input bytes `+0x09..+0x11`; byte `1` (`+0x0a`) is the layout index.
    pub extra: [u8; 9],
    pub width: u32,
    pub height: u32,
    pub depth: u16,
    pub array_size: u16,
    pub mip_levels: u16,
    pub sample_log2: u8,
    /// Input bytes `+0x2c..+0x3b` (color[4] or depth/stencil payload).
    pub clear_data: [u8; 16],
    pub byte_3c: u8,
    pub byte_3d: u8,
    pub byte_3e: u8,
    pub layout_selector: u8,
}

impl WmoRendererGameResourceDesc {
    #[must_use]
    pub const fn layout_index(&self) -> u8 {
        self.extra[1]
    }
}

/// `D3D12_RESOURCE_DESC` emitted by conversion helper `0x1434c1880`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererD3d12ResourceDesc {
    pub dimension: u32,
    pub alignment: u64,
    pub width: u64,
    pub height: u32,
    pub depth_or_array_size: u16,
    pub mip_levels: u16,
    pub format: u32,
    pub sample_count: u32,
    pub sample_quality: u32,
    pub layout: u32,
    pub flags: u32,
}

/// Typed output of conversion helper `0x1434c1880`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererDescConversion {
    pub desc: WmoRendererD3d12ResourceDesc,
    /// Extra output qword from input bytes `+0x09..+0x10`.
    pub extra_qword: u64,
    /// Extra output byte from input byte `+0x11`.
    pub extra_byte: u8,
}

/// Clear-value union kind selected by `D3D12_CLEAR_VALUE` support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoRendererClearValueKind {
    Color,
    DepthStencil,
}

/// Optimized clear value emitted by placed-resource wrapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererClearValue {
    pub format: u32,
    pub kind: WmoRendererClearValueKind,
    /// Union payload bytes at `D3D12_CLEAR_VALUE+4`; unwritten bytes
    /// are zero-filled in the typed model.
    pub data: [u8; 16],
}

/// Typed outcome of placed-resource wrapper `0x1434cd400`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoRendererPlacedResourceOutcome {
    pub function: usize,
    pub vtable_entry: usize,
    pub create_placed_slot: usize,
    pub result_code: u16,
    pub hresult: i32,
    pub created: bool,
    pub cleanup_called: bool,
    pub handle: Option<u64>,
    pub entry: Option<WmoRendererResourceEntry>,
    pub packed: Option<WmoRendererPackedResourceDesc>,
    pub conversion: Option<WmoRendererDescConversion>,
    pub initial_state: u32,
    pub clear_value: Option<WmoRendererClearValue>,
    pub heap_com: u64,
    pub heap_offset: u64,
    pub heap_pointer: u64,
    pub device_removed_reason_queried: bool,
    pub device_removed_reason: Option<i32>,
    pub failure: Option<WmoRendererResourceFailure>,
}

/// `D3D12_HEAP_PROPERTIES` built for `CreateCommittedResource`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererHeapProperties {
    pub heap_type: u32,
    pub cpu_page_property: u32,
    pub memory_pool_preference: u32,
    pub creation_node_mask: u32,
    pub visible_node_mask: u32,
}

/// Companion registration creation path selected by input byte `+0x40`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoRendererResourceCreationPath {
    Committed,
    Reserved,
}

/// Typed outcome of companion wrapper `0x1434cd340` and body
/// `0x1434cffd0`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoRendererCompanionResourceOutcome {
    pub function: usize,
    pub body_function: usize,
    pub vtable_entry: usize,
    pub creation_path: WmoRendererResourceCreationPath,
    pub creation_slot: usize,
    pub heap_properties: Option<WmoRendererHeapProperties>,
    pub heap_flags: u32,
    pub result_code: u16,
    pub hresult: i32,
    pub created: bool,
    pub cleanup_called: bool,
    pub handle: Option<u64>,
    pub entry: Option<WmoRendererResourceEntry>,
    pub packed: Option<WmoRendererPackedResourceDesc>,
    pub conversion: Option<WmoRendererDescConversion>,
    pub initial_state: u32,
    pub clear_value: Option<WmoRendererClearValue>,
    pub allocation_size: u64,
    pub allocation_info_slot: usize,
    pub view_index: u8,
    pub view_table_value: u32,
    pub view_object_present: bool,
    pub view_registration_called: bool,
    pub view_slot: usize,
    pub device_removed_reason_queried: bool,
    pub device_removed_reason: Option<i32>,
    pub failure: Option<WmoRendererResourceFailure>,
}

/// Map a DXGI format to the client engine format code (`0x14349a290`).
#[must_use]
pub fn pinned_renderer_resource_format_code(format: u32) -> u8 {
    WMO_RENDERER_RESOURCE_FORMAT_CODES
        .get(format as usize)
        .copied()
        .unwrap_or(0)
}

/// Map `D3D12_RESOURCE_DIMENSION` to the low-nibble tag used by
/// registration (`TEXTURE1D=2 -> 0`, `TEXTURE2D=3 -> 2`,
/// `TEXTURE3D=4 -> 8`).
#[must_use]
pub fn pinned_renderer_resource_dimension_tag(dimension: u32) -> Option<u32> {
    match dimension {
        2 => Some(0),
        3 => Some(2),
        4 => Some(8),
        _ => None,
    }
}

/// Map `DXGI_SAMPLE_DESC.Count` to its packed 3-bit bucket.
#[must_use]
pub fn pinned_renderer_resource_sample_count_log2(sample_count: u32) -> u32 {
    if sample_count >= 16 {
        4
    } else if sample_count >= 8 {
        3
    } else if sample_count >= 4 {
        2
    } else if sample_count >= 2 {
        1
    } else {
        0
    }
}

/// Reproduce the 7-bit flags mask at entry `+0x18`.
#[must_use]
pub fn pinned_renderer_resource_flags_mask(flags: u32) -> u32 {
    let mut value = ((flags & 4) | 0x32) >> 1;
    if flags & 3 != 0 {
        value |= 4;
    }
    if flags & 8 != 0 {
        value &= !1;
    }
    value & 0x7f
}

/// Pack the exact resource key fields stored in the client entry.
#[must_use]
pub fn pinned_renderer_resource_pack_desc(
    desc: &WmoRendererResourceDesc,
) -> Option<WmoRendererPackedResourceDesc> {
    let tag = pinned_renderer_resource_dimension_tag(desc.dimension)?;
    let format_code = pinned_renderer_resource_format_code(desc.format);
    let sample_log2 = pinned_renderer_resource_sample_count_log2(desc.sample_count);
    let depth = (u32::from(desc.depth_or_array_size).wrapping_sub(1) & 0x7ff) << 12;
    let mips = (u32::from(desc.mip_levels).wrapping_sub(1) & 0xf) << 23;
    let packed = (tag & 0xf)
        | ((u32::from(format_code) & 0xff) << 4)
        | depth
        | mips
        | ((sample_log2 & 0x7) << 27);
    Some(WmoRendererPackedResourceDesc {
        width_m1: (desc.width as u16).wrapping_sub(1),
        height_m1: (desc.height as u16).wrapping_sub(1),
        packed,
        format_code,
        flags_mask: pinned_renderer_resource_flags_mask(desc.flags),
    })
}

/// Map a placed-resource dimension code (`0..=8`) to
/// `D3D12_RESOURCE_DIMENSION`.
#[must_use]
pub fn pinned_renderer_placed_dimension(code: u8) -> Option<u32> {
    match code {
        0 | 1 => Some(2),
        2..=7 => Some(3),
        8 => Some(4),
        _ => None,
    }
}

/// Depth/stencil support predicate from format support table
/// `0x14401ccb0` bit `0x20`.
#[must_use]
pub fn pinned_renderer_format_has_depth_stencil(code: u8) -> bool {
    let index = usize::from(code);
    let word = WMO_RENDERER_FLUSH_CONTEXT_FLAG_20[index / 64];
    (word & (1u64 << (index % 64))) != 0
}

/// Map engine layout index through the selector-selected layout tables.
#[must_use]
pub fn pinned_renderer_placed_layout(selector: u8, layout_index: u8) -> Option<u32> {
    let index = usize::from(layout_index);
    if selector == 0 {
        if index < WMO_RENDERER_PLACED_LAYOUT_TABLE0_LEN {
            WMO_RENDERER_PLACED_LAYOUT_TABLE.get(index + 2).copied()
        } else {
            None
        }
    } else if index < WMO_RENDERER_PLACED_LAYOUT_TABLE1_LEN {
        WMO_RENDERER_PLACED_LAYOUT_TABLE.get(index).copied()
    } else {
        None
    }
}

/// Engine format code to DXGI format using table `0x143fad800`.
#[must_use]
pub fn pinned_renderer_placed_format_default(code: u8) -> Option<u32> {
    WMO_RENDERER_PLACED_FORMAT_TABLE_DEFAULT
        .get(usize::from(code))
        .copied()
}

/// Engine format code to DXGI format using table `0x143fad5d0`.
#[must_use]
pub fn pinned_renderer_placed_format_selected(code: u8) -> Option<u32> {
    WMO_RENDERER_PLACED_FORMAT_TABLE_SELECTED
        .get(usize::from(code))
        .copied()
}

/// Engine format code to clear-value DXGI format using table
/// `0x143fae360` (identical to the default table for `0..=0x88`).
#[must_use]
pub fn pinned_renderer_placed_format_clear(code: u8) -> Option<u32> {
    pinned_renderer_placed_format_default(code)
}

/// Reproduce pack helper `0x1434a58f0`.
#[must_use]
pub fn pinned_renderer_placed_pack(
    desc: &WmoRendererGameResourceDesc,
) -> WmoRendererPackedResourceDesc {
    let size_field = if desc.dimension_code == 8 {
        u32::from(desc.depth)
    } else {
        u32::from(desc.array_size)
    };
    let packed = (u32::from(desc.dimension_code) & 0xf)
        | (u32::from(desc.format_code) << 4)
        | ((size_field.wrapping_sub(1) & 0x7ff) << 12)
        | ((u32::from(desc.mip_levels).wrapping_sub(1) & 0xf) << 23)
        | ((u32::from(desc.sample_log2) & 0x7) << 27)
        | (u32::from(desc.byte_3c & 1) << 31)
        | (u32::from(desc.byte_3d & 1) << 30);
    let flags_mask = (desc.flags & 0x7f) | (u32::from(desc.byte_3e & 1) << 7);
    WmoRendererPackedResourceDesc {
        width_m1: (desc.width as u16).wrapping_sub(1),
        height_m1: (desc.height as u16).wrapping_sub(1),
        packed,
        format_code: desc.format_code,
        flags_mask,
    }
}

/// Reproduce descriptor conversion helper `0x1434c1880`.
#[must_use]
pub fn pinned_renderer_placed_convert(
    desc: &WmoRendererGameResourceDesc,
) -> Option<WmoRendererDescConversion> {
    let dimension = pinned_renderer_placed_dimension(desc.dimension_code)?;
    if usize::from(desc.format_code) >= WMO_RENDERER_PLACED_FORMAT_TABLE_LEN {
        return None;
    }
    let layout = pinned_renderer_placed_layout(desc.layout_selector, desc.layout_index())?;
    let has_depth = pinned_renderer_format_has_depth_stencil(desc.format_code);
    let format = if desc.byte_3c != 0 || (has_depth && (desc.flags & 1) != 0) {
        pinned_renderer_placed_format_selected(desc.format_code)?
    } else {
        pinned_renderer_placed_format_default(desc.format_code)?
    };
    let depth_or_array_size = match desc.dimension_code {
        6 | 7 => desc.array_size.wrapping_mul(6),
        8 => desc.depth,
        _ => desc.array_size,
    };
    let sample_count = 1u32 << (desc.sample_log2 & 31);
    let mut flags = 0u32;
    if desc.flags & 2 != 0 {
        flags |= 4;
    }
    if desc.flags & 4 != 0 {
        if has_depth {
            if desc.flags & 1 == 0 {
                flags |= 8;
            }
            flags |= 2;
        } else {
            flags |= 1;
        }
    }
    if desc.flags & 0x40 != 0 {
        flags |= 0x20;
    }
    let mut extra_bytes = [0u8; 8];
    extra_bytes.copy_from_slice(&desc.extra[..8]);
    Some(WmoRendererDescConversion {
        desc: WmoRendererD3d12ResourceDesc {
            dimension,
            alignment: 0,
            width: u64::from(desc.width),
            height: desc.height,
            depth_or_array_size,
            mip_levels: desc.mip_levels,
            format,
            sample_count,
            sample_quality: 0,
            layout,
            flags,
        },
        extra_qword: u64::from_le_bytes(extra_bytes),
        extra_byte: desc.extra[8],
    })
}

/// Lookup in the optional view table `0x143fae720` (valid indices 0..=8).
#[must_use]
pub fn pinned_renderer_companion_view_value(index: u8) -> Option<u32> {
    WMO_RENDERER_COMPANION_VIEW_TABLE
        .get(usize::from(index))
        .copied()
}

/// Compute committed-resource heap flags from input flags bit 6 and
/// manager `+0xc0` state.
#[must_use]
pub fn pinned_renderer_companion_heap_flags(input_flags: u32, manager_c0_nonzero: bool) -> u32 {
    let mut value = (input_flags >> 6) & 1;
    if manager_c0_nonzero {
        value |= WMO_RENDERER_D3D12_HEAP_FLAG_CREATE_NOT_ZEROED;
    }
    value
}

/// Reproduce the common resource error classification
/// (`0x1434cd1c0` and `0x1434cd400`).
/// Returns `(result_code, effective_hresult, device_removed_reason_queried)`.
#[must_use]
pub fn pinned_renderer_resource_error_code(
    hresult: i32,
    device_removed_reason: Option<i32>,
) -> (u16, i32, bool) {
    let queried = matches!(
        hresult,
        WMO_RENDERER_HRESULT_DEVICE_REMOVED
            | WMO_RENDERER_HRESULT_FAIL
            | WMO_RENDERER_HRESULT_ACCESS_DENIED
    );
    let mut effective = hresult;
    if queried
        && let Some(reason) = device_removed_reason
        && reason < 0
    {
        effective = reason;
    }
    let (code, out) = if effective == 0 {
        (WMO_RENDERER_RESOURCE_CODE_OK_400, 0)
    } else if matches!(
        effective,
        WMO_RENDERER_HRESULT_DEVICE_HUNG
            | WMO_RENDERER_HRESULT_DEVICE_RESET
            | WMO_RENDERER_HRESULT_DRIVER_INTERNAL_ERROR
            | WMO_RENDERER_HRESULT_DEVICE_REMOVED
            | WMO_RENDERER_HRESULT_INVALID_CALL
    ) {
        (WMO_RENDERER_RESOURCE_CODE_DEVICE_LOST, effective)
    } else if effective == WMO_RENDERER_HRESULT_OUT_OF_MEMORY {
        (
            WMO_RENDERER_RESOURCE_CODE_OUT_OF_MEMORY,
            WMO_RENDERER_HRESULT_OUT_OF_MEMORY,
        )
    } else {
        (WMO_RENDERER_RESOURCE_CODE_FAIL, effective)
    };
    (code, out, queried)
}

/// Reproduce `0x1434cd1c0` HRESULT classification.
/// Returns `(result_code, effective_hresult, device_removed_reason_queried)`.
#[must_use]
pub fn pinned_renderer_open_shared_error_code(
    hresult: i32,
    device_removed_reason: Option<i32>,
) -> (u16, i32, bool) {
    pinned_renderer_resource_error_code(hresult, device_removed_reason)
}

/// Typed outcome of renderer vtable slots `+0x140` and `+0x148`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererDeviceStateOutcome {
    pub slot_8003: usize,
    pub record_8003: Option<WmoRendererStateRecord>,
    pub slot_8007: usize,
    pub record_8007: Option<WmoRendererStateRecord>,
}

/// Typed result of renderer vtable `+0x190` direct index bind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererIndexBindOutcome {
    pub applied: bool,
    pub block_bit: u32,
    pub block_bits: u32,
    pub state_update: Option<WmoRendererStateUpdate>,
    pub command: Option<WmoRendererMaterialBindCommand>,
    pub optional_resource_queued: bool,
}

impl WmoRendererIndexBindOutcome {
    /// Decode the emitted slot `+0x158` command as an index buffer view.
    #[must_use]
    pub const fn index_buffer_view(&self) -> Option<WmoRendererIndexBufferView> {
        match self.command {
            Some(command) => Some(command.index_buffer_view()),
            None => None,
        }
    }
}

/// One 24-byte entry in the shading-rate object array processed by
/// renderer slot `+0x198`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererShadingRateEntry {
    /// Resolved `ID3D12Resource*` passed for entry 0 when
    /// `resource_pointer` is non-null.
    pub resolved_resource: u64,
    /// Qword at entry `+0x00` used as resource-table value.
    pub resource_pointer: u64,
    /// Dword at entry `+0x08` copied to state record `+0x14`.
    pub value: u32,
    /// Dword at entry `+0x0c` (combined resource-table key low).
    pub key_low: u32,
    /// Word at entry `+0x10` (combined resource-table key high).
    pub key_high: u16,
    /// Byte at entry `+0x12`; non-zero skips entry state processing.
    pub state: u8,
}

/// Resource-table update for slot `+0x198` entry 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererShadingResourceUpdate {
    pub key: u64,
    pub entry_created: bool,
    pub update_emitted: bool,
    pub previous_resource: u64,
    pub new_resource: u64,
    pub record: Option<WmoRendererStateRecord>,
}

/// State-table update for one shading-rate entry (`query 0x1515`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererShadingEntryUpdate {
    pub slot: u32,
    pub entry_created: bool,
    pub update_emitted: bool,
    pub previous_state: u8,
    pub new_state: u8,
    pub record: Option<WmoRendererStateRecord>,
}

/// Typed `ID3D12GraphicsCommandList5::RSSetShadingRateImage` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererShadingRateImage {
    pub slot: usize,
    pub resource: u64,
}

/// Typed result of renderer vtable `+0x198` shading-rate path.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererShadingRateOutcome {
    pub applied: bool,
    pub frame_flag: bool,
    pub block_bit: u32,
    pub block_bits: u32,
    pub resource_update: Option<WmoRendererShadingResourceUpdate>,
    pub entry_updates: Vec<WmoRendererShadingEntryUpdate>,
    pub command: Option<WmoRendererShadingRateImage>,
}

/// Constant 32-bit outputs written by renderer vtable `+0x170`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererDefaultOutputs {
    pub output0: u32,
    pub output1: u32,
    pub output2: u32,
    pub output3: u32,
    pub output4: u32,
    pub output5: u32,
}

/// Pinned output tuple written by `0x1433e8f60` (`+0x170`).
#[must_use]
pub const fn pinned_renderer_default_outputs() -> WmoRendererDefaultOutputs {
    WmoRendererDefaultOutputs {
        output0: WMO_RENDERER_DEFAULT_OUTPUT_ZERO,
        output1: WMO_RENDERER_DEFAULT_OUTPUT_ONE,
        output2: WMO_RENDERER_DEFAULT_OUTPUT_ZERO,
        output3: WMO_RENDERER_DEFAULT_OUTPUT_ONE,
        output4: WMO_RENDERER_DEFAULT_OUTPUT_ZERO,
        output5: WMO_RENDERER_DEFAULT_OUTPUT_ONE,
    }
}

/// One object entry consumed by renderer slot `+0x178`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererModelArrayEntry {
    /// False stops the native loop at this array position.
    pub present: bool,
    /// Byte `[object+0x1d]`; zero enables state registration.
    pub object_state_byte: u8,
    /// Abstract key for `[object+0x10]` state-table lookup/record.
    pub state_key: u64,
    /// Qword at `[[object+0x10]+0x08]`.
    pub buffer_base: u64,
    /// Per-entry dword added to `buffer_base` (arg6 array).
    pub buffer_offset: u32,
    /// Per-entry dword copied to `SizeInBytes` (arg7 array).
    pub size_in_bytes: u32,
    /// Stride dword resolved through the arg4 descriptor chain.
    pub stride_in_bytes: u32,
    /// Optional resource at `[[object+0x10]+0x58]`.
    pub optional_resource: Option<u64>,
}

/// Typed result of renderer vtable `+0x178` model-array submit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererModelArrayOutcome {
    pub applied: bool,
    pub start_slot: u32,
    pub processed_count: u32,
    pub block_bit: u32,
    pub block_bits: u32,
    pub state_updates: Vec<WmoRendererStateUpdate>,
    pub command_slot: usize,
    pub records: Vec<WmoRendererVertexBufferView>,
    pub queued_resources: Vec<u64>,
}

/// Typed `ID3D12GraphicsCommandList::DrawIndexedInstanced` (`+0x68`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererDrawIndexedInstanced {
    pub slot: usize,
    pub index_count_per_instance: u32,
    pub instance_count: u32,
    pub start_index_location: u32,
    pub base_vertex_location: i32,
    pub start_instance_location: u32,
}

/// One descriptor-prepare metadata entry (`24`-byte entry seen by
/// `0x1434e2e00`; only the fields consumed by prepare are typed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererPrepareEntry {
    /// Dword at entry `+0x0c`.
    pub descriptor_count: u32,
    /// Byte at entry `+0x14`; when non-zero counts come from the
    /// prepare count table indexed by the mask bit.
    pub table_indexed: bool,
    /// Byte at `[entry.qword0 + 4]`; value `3` selects ring 0,
    /// otherwise ring 1 during descriptor flush.
    pub ring_selector: u8,
    /// Dword at entry `+0x10` (source descriptor base index).
    pub source_base_index: u32,
}

/// One count-table row (`8` bytes: base dword `+0x00`, count `+0x04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererPrepareCount {
    pub base: u32,
    pub count: u32,
}

/// State of one descriptor heap ring used by device prepare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererDescriptorRing {
    /// First byte at `[ring+0x08]`; non-zero skips mask processing.
    pub skip: bool,
    /// Byte at ring `+0x28`; set after a new page allocation and
    /// cleared after `SetDescriptorHeaps`.
    pub dirty: bool,
    /// `ID3D12DescriptorHeap*` read from `[ring+0x10]+0xf0`.
    pub heap_handle: u64,
    pub page_present: bool,
    pub page_capacity: u32,
    pub page_used: u32,
    pub page_offset: u32,
    /// Allocation granularity used when a new page is allocated
    /// (typed model of `0x1434c25b0` rounding).
    pub page_alloc_unit: u32,
    /// Descriptor heap type passed to `CopyDescriptors` (`[ring+0x10]+0xf8`).
    pub heap_type: u32,
    /// Descriptor byte stride (`[ring+0x10]+0xfc`).
    pub descriptor_stride: u32,
    /// CPU descriptor handle base of the active page (`page+0x10`).
    pub page_cpu_base: u64,
    /// GPU descriptor handle base of the active page (`page+0x20`).
    pub page_gpu_base: u64,
}

/// Typed device descriptor-prepare state behind `device+0xf8`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererDevicePrepareState {
    pub active_mask: u64,
    pub pending_mask: u64,
    pub ring0_mask: u64,
    pub ring1_mask: u64,
    pub flags: u8,
    pub entries: Vec<WmoRendererPrepareEntry>,
    pub counts: Vec<WmoRendererPrepareCount>,
    pub rings: [WmoRendererDescriptorRing; 2],
}

/// One descriptor-ring commit call made by device prepare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererDescriptorCommit {
    pub ring: u8,
    pub count: u32,
    pub mode: u8,
    pub returned: bool,
}

/// Typed `ID3D12GraphicsCommandList::SetDescriptorHeaps` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoRendererSetDescriptorHeaps {
    pub slot: usize,
    pub count: u32,
    pub heaps: Vec<u64>,
}

/// Typed `ID3D12Device::CopyDescriptors` call emitted by flush helper
/// `0x1434e36f0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererCopyDescriptors {
    pub slot: usize,
    pub dst_range_count: u32,
    pub dst_cpu_handle: u64,
    pub dst_range_size: u32,
    pub src_range_count: u32,
    pub source_start_index: u32,
    pub heap_type: u32,
    pub descriptor_stride: u32,
}

/// Typed `ID3D12GraphicsCommandList::SetGraphicsRootDescriptorTable`
/// call emitted by flush helper `0x1434e36f0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererSetGraphicsRootDescriptorTable {
    pub slot: usize,
    pub root_index: u32,
    pub gpu_handle: u64,
}

/// Typed descriptor flush operation for one pending metadata index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererDescriptorFlush {
    pub index: u32,
    pub ring: u8,
    pub count: u32,
    pub source_start_index: u32,
    pub copy_descriptors: WmoRendererCopyDescriptors,
    pub set_root_descriptor_table: WmoRendererSetGraphicsRootDescriptorTable,
    pub skipped: bool,
    pub failed: bool,
}

/// Typed outcome of device descriptor prepare `0x1434e2e00`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererDevicePrepareOutcome {
    pub ring_commits: Vec<WmoRendererDescriptorCommit>,
    pub set_descriptor_heaps: Option<WmoRendererSetDescriptorHeaps>,
    pub flushed_indices: Vec<u32>,
    pub flushes: Vec<WmoRendererDescriptorFlush>,
    pub active_mask_before: u64,
    pub active_mask_after: u64,
    pub pending_mask_after: u64,
    pub flags_after: u8,
    pub descriptor_heap_flag_set: bool,
    pub descriptor_heap_flag_cleared: bool,
}

/// Mutable state of the descriptor queue fence-sync object
/// (`context+0x3d8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererFenceSyncState {
    pub status_hresult: i32,
    pub status_payload: u64,
    pub sequence: u64,
    pub callback_pending: bool,
}

/// Inputs forwarded to fence sync `0x1434e2610`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererFenceSyncInput {
    pub completed_value: u64,
    pub signal_hresult: i32,
    pub fence_hresult: i32,
    pub device_removed_reason: Option<i32>,
    pub event_handle: u64,
}

/// Typed outcome of descriptor queue fence sync `0x1434e2610`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererFenceSyncOutcome {
    pub function: usize,
    pub prepare_function: usize,
    pub precheck_called: bool,
    pub precheck_result_code: u16,
    pub precheck_hresult: i32,
    pub sequence_before: u64,
    pub sequence_after: u64,
    pub callback_sequence: Option<u64>,
    pub completed_value: u64,
    pub pool_release_completed_called: bool,
    pub pool_release_completed_value: u64,
    pub signal_slot: usize,
    pub signal_called: bool,
    pub signal_value: u64,
    pub fence_slot: usize,
    pub set_event_called: bool,
    pub event_wait_called: bool,
    pub event_handle: u64,
    pub wait_timeout: u32,
    pub pool_release_sequence_called: bool,
    pub pool_release_sequence_value: u64,
    pub device_removed_reason_queried: bool,
    pub result_code: u16,
    pub hresult: i32,
    pub success: bool,
}

/// Reclaimed descriptor page installed after fence sync before the
/// single flush retry (typed abstraction of page reuse in
/// `0x1434e36f0`/`0x1434c20f0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererReclaimedDescriptorPage {
    pub present: bool,
    pub capacity: u32,
    pub page_offset: u32,
    pub page_cpu_base: u64,
    pub page_gpu_base: u64,
    pub heap_type: u32,
    pub descriptor_stride: u32,
}

/// Typed outcome of descriptor flush helper retry path
/// (`0x1434e36f0` first failure -> `0x1434e2610` fence sync -> one
/// retry).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererDescriptorRetryOutcome {
    pub first_failed: bool,
    pub fence_sync: Option<WmoRendererFenceSyncOutcome>,
    pub reclaimed_page_applied: bool,
    pub retry_failed: bool,
    pub fatal_called: bool,
    pub final_flush: WmoRendererDescriptorFlush,
    pub source_handle: Option<u64>,
}

/// Caller-supplied source/destination descriptor byte storage modeling
/// the opaque descriptor memory referenced by `CopyDescriptors` in
/// `0x1434e36f0`. Handles live in the `P+0x50` qword array; each handle
/// selects one `descriptor_stride`-byte descriptor payload.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererDescriptorByteTable {
    pub descriptor_stride: u32,
    pub source_handles: Vec<u64>,
    pub source_descriptors: Vec<Vec<u8>>,
    pub destination_bytes: Vec<u8>,
}

/// Exact opaque descriptor bytes produced by one successful flush copy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererDescriptorByteCopyOutcome {
    pub source_start_index: u32,
    pub count: u32,
    pub descriptor_stride: u32,
    pub source_byte_offset: u64,
    pub destination_byte_offset: u64,
    pub byte_count: u64,
    pub source_handle: u64,
    pub destination_handle: u64,
    pub root_gpu_handle: u64,
    pub copied_bytes: Vec<u8>,
}

/// Failure reasons for descriptor byte-copy validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoRendererDescriptorCopyError {
    FailedFlush,
    EmptyCopy,
    SourceHandleOutOfRange,
    SourceDescriptorMissing,
    DescriptorLengthMismatch,
    DestinationOutOfRange,
    RangeOverflow,
}

impl WmoRendererDescriptorByteTable {
    /// Reproduce the opaque `CopyDescriptors` byte effect of a successful
    /// `flush_descriptor_index` record: validate the contiguous source
    /// handle/descriptor slice `[source_start, source_start + count)`,
    /// copy `count * stride` bytes into `destination_bytes`, and return
    /// the exact byte payload plus destination CPU handle and root GPU
    /// handle.
    pub fn copy_flush_bytes(
        &mut self,
        flush: &WmoRendererDescriptorFlush,
        destination_byte_offset: u64,
    ) -> Result<WmoRendererDescriptorByteCopyOutcome, WmoRendererDescriptorCopyError> {
        if flush.failed || flush.skipped {
            return Err(WmoRendererDescriptorCopyError::FailedFlush);
        }
        if flush.count == 0 || self.descriptor_stride == 0 {
            return Err(WmoRendererDescriptorCopyError::EmptyCopy);
        }
        let start = usize::try_from(flush.source_start_index)
            .map_err(|_| WmoRendererDescriptorCopyError::RangeOverflow)?;
        let count = usize::try_from(flush.count)
            .map_err(|_| WmoRendererDescriptorCopyError::RangeOverflow)?;
        let end = start
            .checked_add(count)
            .ok_or(WmoRendererDescriptorCopyError::RangeOverflow)?;
        if end > self.source_handles.len() || end > self.source_descriptors.len() {
            return Err(WmoRendererDescriptorCopyError::SourceHandleOutOfRange);
        }
        let stride = usize::try_from(self.descriptor_stride)
            .map_err(|_| WmoRendererDescriptorCopyError::RangeOverflow)?;
        let mut copied = Vec::with_capacity(count.saturating_mul(stride));
        for descriptor in &self.source_descriptors[start..end] {
            if descriptor.is_empty() {
                return Err(WmoRendererDescriptorCopyError::SourceDescriptorMissing);
            }
            if descriptor.len() != stride {
                return Err(WmoRendererDescriptorCopyError::DescriptorLengthMismatch);
            }
            copied.extend_from_slice(descriptor);
        }
        let byte_count = u64::try_from(copied.len())
            .map_err(|_| WmoRendererDescriptorCopyError::RangeOverflow)?;
        let destination_end = destination_byte_offset
            .checked_add(byte_count)
            .ok_or(WmoRendererDescriptorCopyError::RangeOverflow)?;
        let destination_end_usize = usize::try_from(destination_end)
            .map_err(|_| WmoRendererDescriptorCopyError::RangeOverflow)?;
        if destination_end_usize > self.destination_bytes.len() {
            return Err(WmoRendererDescriptorCopyError::DestinationOutOfRange);
        }
        let destination_offset_usize = usize::try_from(destination_byte_offset)
            .map_err(|_| WmoRendererDescriptorCopyError::RangeOverflow)?;
        self.destination_bytes[destination_offset_usize..destination_end_usize]
            .copy_from_slice(&copied);
        Ok(WmoRendererDescriptorByteCopyOutcome {
            source_start_index: flush.source_start_index,
            count: flush.count,
            descriptor_stride: self.descriptor_stride,
            source_byte_offset: u64::try_from(start.saturating_mul(stride)).unwrap_or(u64::MAX),
            destination_byte_offset,
            byte_count,
            source_handle: self.source_handles[start],
            destination_handle: flush.copy_descriptors.dst_cpu_handle,
            root_gpu_handle: flush.set_root_descriptor_table.gpu_handle,
            copied_bytes: copied,
        })
    }
}

/// Typed `D3D12_RESOURCE_BARRIER` (`+0xd0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoRendererResourceBarrier {
    Transition {
        flags: u32,
        resource: u64,
        subresource: u32,
        state_before: u32,
        state_after: u32,
    },
    Aliasing {
        resource_before: u64,
        resource_after: u64,
    },
    Uav {
        resource: u64,
    },
}

/// Typed `ID3D12Device::CreateCommandList` facts for the device wrapper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoRendererCommandListCreate {
    pub create_command_list_slot: usize,
    pub close_slot: usize,
    pub parent_device_offset: usize,
    pub command_allocator_offset: usize,
    pub wrapper_command_list_offset: usize,
    pub node_mask: u32,
    pub command_list_type: u32,
    pub initial_state_null: bool,
}

/// Pinned `CreateCommandList` call parameters from `0x1434e04a0`.
#[must_use]
pub const fn pinned_renderer_command_list_create() -> WmoRendererCommandListCreate {
    WmoRendererCommandListCreate {
        create_command_list_slot: WMO_RENDERER_D3D12_CREATE_COMMAND_LIST_SLOT,
        close_slot: WMO_RENDERER_D3D12_CLOSE_SLOT,
        parent_device_offset: WMO_RENDERER_PARENT_D3D12_DEVICE_OFFSET,
        command_allocator_offset: WMO_RENDERER_PARENT_COMMAND_ALLOCATOR_OFFSET,
        wrapper_command_list_offset: WMO_RENDERER_DEVICE_COMMAND_LIST_OFFSET,
        node_mask: 0,
        command_list_type: 0,
        initial_state_null: true,
    }
}

impl WmoRendererMaterialBindCommand {
    /// Interpret the command as a `D3D12_INDEX_BUFFER_VIEW`.
    #[must_use]
    pub const fn index_buffer_view(&self) -> WmoRendererIndexBufferView {
        WmoRendererIndexBufferView {
            buffer_location: self.address,
            size_in_bytes: self.material_id,
            format: self.command_code,
        }
    }
}

impl WmoRendererBatchDrawCommand {
    /// Interpret the forwarded slot `+0x68` command as
    /// `DrawIndexedInstanced`.
    #[must_use]
    pub const fn draw_indexed_instanced(&self) -> WmoRendererDrawIndexedInstanced {
        WmoRendererDrawIndexedInstanced {
            slot: self.slot,
            index_count_per_instance: self.batch_word,
            instance_count: self.arg_r8,
            start_index_location: self.batch_dword,
            base_vertex_location: self.stack_arg_5 as i32,
            start_instance_location: self.stack_arg_6,
        }
    }
}

impl WmoRendererSubmitCommand {
    /// Interpret submit records as `D3D12_VERTEX_BUFFER_VIEW` entries.
    #[must_use]
    pub fn vertex_buffer_views(&self) -> Vec<WmoRendererVertexBufferView> {
        self.records
            .iter()
            .map(|record| WmoRendererVertexBufferView {
                buffer_location: record.address,
                size_in_bytes: record.handle_state,
                stride_in_bytes: record.model_word,
            })
            .collect()
    }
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
    pub draw_indexed_instanced: Option<WmoRendererDrawIndexedInstanced>,
    pub draw_instanced: Option<WmoRendererDrawInstanced>,
}

/// Pending-command object referenced by a device flush entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererPendingObject {
    /// Qword at object `+0x00` (copied into flush records).
    pub handle: u64,
    /// Qword at object `+0x10` (case 8 record payload).
    pub field10: u64,
    /// Dword at object `+0x14`; high nibble shift drives context byte.
    pub field14: u32,
    /// Dword at object `+0x1c`; high nibble shift drives case 8 context.
    pub field1c: u32,
    /// Dword at object `+0x24` (case 8 record field).
    pub field24: u32,
    /// Optional resource pointer at object `+0x28` (case 8).
    pub resource28: Option<u64>,
    /// Optional resource pointer at object `+0x58` (types 0..3, 9..12).
    pub resource58: Option<u64>,
    /// Optional resource pointer at object `+0x60` (types 4..7, 9..12).
    pub resource60: Option<u64>,
}

/// 24-byte pending device command consumed by `0x1434de7d0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererPendingCommand {
    /// Object pointer at entry `+0x00`.
    pub object: Option<WmoRendererPendingObject>,
    /// Second object pointer at entry `+0x08` (types 9..12).
    pub second: Option<WmoRendererPendingObject>,
    /// Command type byte at entry `+0x10` (`0..12`; larger types skip).
    pub command_type: u8,
    /// Byte at entry `+0x11` (lookup/selector index).
    pub selector_a: u8,
    /// Byte at entry `+0x12` (lookup/state selector).
    pub selector_b: u8,
    /// Dword at entry `+0x14` (types 4..6 record field).
    pub flags: u32,
}

/// 32-byte record emitted to command-list slot `+0xd0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoRendererFlushRecord {
    /// Qword at record `+0x00`: kind `1`/`2` or kind `0` with opcode
    /// packed in the high dword.
    pub word0: u64,
    /// Qword at record `+0x08`.
    pub word8: u64,
    /// Qword at record `+0x10` (kind `1`/`2`) or packed dwords
    /// `{dword16, dword20}` (kind `0`).
    pub word16: u64,
    /// Dword at record `+0x18`.
    pub word24: u32,
    /// Dword at record `+0x1c` (modeled as zero padding).
    pub word28: u32,
}

impl WmoRendererFlushRecord {
    /// Decode the raw 32-byte record as a `D3D12_RESOURCE_BARRIER`.
    #[must_use]
    pub fn barrier(&self) -> Option<WmoRendererResourceBarrier> {
        let barrier_type = (self.word0 & 0xffff_ffff) as u32;
        let flags = (self.word0 >> 32) as u32;
        match barrier_type {
            0 => Some(WmoRendererResourceBarrier::Transition {
                flags,
                resource: self.word8,
                subresource: (self.word16 & 0xffff_ffff) as u32,
                state_before: (self.word16 >> 32) as u32,
                state_after: self.word24,
            }),
            1 => Some(WmoRendererResourceBarrier::Aliasing {
                resource_before: self.word8,
                resource_after: self.word16,
            }),
            2 => Some(WmoRendererResourceBarrier::Uav {
                resource: self.word8,
            }),
            _ => None,
        }
    }
}

/// Typed result of device pending-command flush `0x1434de7d0`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoRendererDeviceFlushOutcome {
    pub input_count: u32,
    pub emitted_count: u32,
    pub skipped_types: u32,
    pub command_list_slot: usize,
    pub records: Vec<WmoRendererFlushRecord>,
    pub barriers: Vec<WmoRendererResourceBarrier>,
    pub queue_items: Vec<u64>,
    pub queue_capacity: u32,
    pub queue_grow_count: u32,
    pub pending_cleared: bool,
}

/// Pinned selector mask mapping from `0x1434c1a30` / `0x1434de931`.
#[must_use]
pub fn pinned_renderer_flush_selector_mask(selector: u8, context: u8) -> u32 {
    match selector {
        1 | 3 => 0x80,
        2 | 4 => 0xa0,
        5 => 0x40,
        6 => 0x60,
        7 | 9 => 0xc0,
        8 => 0xe0,
        10 => 0x20,
        11 | 12 => 0x8,
        13 | 14 => {
            let word = usize::from(context) / 64;
            let bit = 1u64 << (context % 64);
            if WMO_RENDERER_FLUSH_CONTEXT_FLAG_20[word] & bit != 0 {
                0x10
            } else {
                4
            }
        }
        16 | 17 => 0x400,
        18 => 0x800,
        19 => 0x1000,
        20 => 0x2000,
        21 => 0x0100_0000,
        _ => 0,
    }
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
    pub pair_bytes: [u8; 2],
    pub render_state: BTreeMap<u64, WmoRendererStateEntry>,
    pub shading_rate_enabled: bool,
    pub shading_resources: BTreeMap<u64, u64>,
    pub shading_entries: BTreeMap<u64, WmoRendererStateEntry>,
    pub resource_entries: BTreeMap<u64, WmoRendererResourceEntry>,
    pub resource_list0: Vec<u64>,
    pub resource_list1: Vec<u64>,
    pub resource_total_bytes: u64,
    pub next_resource_handle: u64,
    pub resource_open_calls: u32,
    pub resource_register_calls: u32,
    pub placed_resource_calls: u32,
    pub companion_resource_calls: u32,
    pub manager_c0_nonzero: bool,
    pub view_object_present: bool,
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
            pair_bytes: [0, 0],
            render_state: BTreeMap::new(),
            shading_rate_enabled: false,
            shading_resources: BTreeMap::new(),
            shading_entries: BTreeMap::new(),
            resource_entries: BTreeMap::new(),
            resource_list0: Vec::new(),
            resource_list1: Vec::new(),
            resource_total_bytes: 0,
            next_resource_handle: WMO_RENDERER_RESOURCE_HANDLE_BASE,
            resource_open_calls: 0,
            resource_register_calls: 0,
            placed_resource_calls: 0,
            companion_resource_calls: 0,
            manager_c0_nonzero: false,
            view_object_present: false,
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

    fn begin_batch_draw_state(
        &mut self,
        batch_word: u32,
        arg_r8: u32,
        trace_arg: u8,
    ) -> (bool, WmoRendererBatchDrawOutcome) {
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
            draw_indexed_instanced: None,
            draw_instanced: None,
        };
        if !gate_passed {
            return (false, outcome);
        }
        if divisor == 0 {
            outcome.divide_by_zero = true;
            outcome.failure_flags = self.failure_flags;
            return (false, outcome);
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
        (true, outcome)
    }

    /// Reproduce the full renderer `+0x1b0` batch-draw path:
    /// gate, table lookup/division, accumulator update, block bit,
    /// device flush/prepare hooks, and `DrawIndexedInstanced` slot
    /// `+0x68` forwarding.
    pub fn dispatch_batch_draw_full(
        &mut self,
        batch_word: u32,
        arg_r8: u32,
        batch_dword: u32,
        stack_arg_5: u32,
        stack_arg_6: u32,
        trace_arg: u8,
    ) -> WmoRendererBatchDrawOutcome {
        let (ready, mut outcome) = self.begin_batch_draw_state(batch_word, arg_r8, trace_arg);
        if !ready {
            return outcome;
        }
        let command = WmoRendererBatchDrawCommand {
            slot: WMO_RENDERER_COMMAND_BATCH_SLOT,
            batch_word,
            arg_r8,
            batch_dword,
            stack_arg_5,
            stack_arg_6,
            byte_arg_7: trace_arg,
        };
        outcome.draw_indexed_instanced = Some(command.draw_indexed_instanced());
        outcome.command = Some(command);
        self.tls_guard_active = false;
        outcome.tls_guard_cleared = !self.tls_guard_active;
        outcome
    }

    /// Reproduce renderer vtable `+0x1a8` (`0x143480cd0`), the
    /// `DrawInstanced` variant sharing the `+0x1b0` gate, accumulator,
    /// flush, and prepare path.
    pub fn dispatch_draw_instanced_full(
        &mut self,
        vertex_count: u32,
        instance_count: u32,
        start_vertex_location: u32,
        start_instance_location: u32,
        trace_arg: u8,
    ) -> WmoRendererBatchDrawOutcome {
        let (ready, mut outcome) =
            self.begin_batch_draw_state(vertex_count, instance_count, trace_arg);
        if !ready {
            return outcome;
        }
        outcome.draw_instanced = Some(WmoRendererDrawInstanced {
            slot: WMO_RENDERER_D3D12_DRAW_INSTANCED_SLOT,
            vertex_count_per_instance: vertex_count,
            instance_count,
            start_vertex_location,
            start_instance_location,
        });
        self.tls_guard_active = false;
        outcome.tls_guard_cleared = !self.tls_guard_active;
        outcome
    }

    /// Reproduce renderer vtable `+0x1a0` (`0x143480de0`):
    /// when a non-null source is supplied, copy its first two bytes to
    /// the state fields at interface offsets `+0x582`/`+0x583`.
    pub fn set_pair_bytes(&mut self, source: Option<[u8; 2]>) -> WmoRendererPairBytesOutcome {
        let updated = source.is_some();
        if let Some(bytes) = source {
            self.pair_bytes = bytes;
        }
        WmoRendererPairBytesOutcome {
            updated,
            bytes: self.pair_bytes,
        }
    }

    /// Reproduce renderer vtable `+0x1b8` (`0x14347ca30`, primary
    /// signature selector `[context+0xe70]`) and `+0x1c0`
    /// (`0x14347cc20`, secondary selector `[context+0xe78]`):
    /// gate, ring block-bit update, optional state-table registration
    /// (`query word 0x404`, desired state `4`), trace/flush/prepare
    /// hooks, `ExecuteIndirect` slot `+0x1d8`, and post-call cleanup
    /// queue insertion.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_execute_indirect_full(
        &mut self,
        signature_offset: usize,
        command_signature: u64,
        max_command_count: u32,
        argument_buffer: u64,
        argument_buffer_offset: u32,
        object_state_byte: u8,
        state_key: u64,
        cleanup_token: Option<u64>,
        trace_arg: u8,
    ) -> WmoRendererIndirectOutcome {
        let gate_passed = self.batch_gate();
        let mut outcome = WmoRendererIndirectOutcome {
            gate_passed,
            failure_flags: self.failure_flags,
            block_bit: 0,
            block_bits: self.batch_block_bits,
            trace_arg,
            flush_called: false,
            prepare_called: false,
            flush_calls: self.device_flush_calls,
            prepare_calls: self.device_prepare_calls,
            tls_guard_cleared: false,
            state_update: None,
            execute: None,
        };
        if !gate_passed {
            return outcome;
        }
        let block_bit = 1u32 << (self.batch_block_index & 31);
        self.batch_block_bits |= block_bit;
        self.tls_guard_active = true;
        outcome.block_bit = block_bit;
        outcome.block_bits = self.batch_block_bits;
        if object_state_byte == 0 {
            match self.render_state.get(&state_key).copied() {
                Some(entry) if entry.state == WMO_RENDERER_INDIRECT_STATE_TYPE => {}
                Some(entry) => {
                    let previous = entry.state;
                    if let Some(entry) = self.render_state.get_mut(&state_key) {
                        entry.state = WMO_RENDERER_INDIRECT_STATE_TYPE;
                    }
                    outcome.state_update = Some(WmoRendererStateUpdate {
                        query_word: WMO_RENDERER_INDIRECT_STATE_QUERY_WORD,
                        desired_state: WMO_RENDERER_INDIRECT_STATE_TYPE,
                        key: state_key,
                        entry_created: false,
                        previous_state: previous,
                        update_emitted: true,
                        record_byte10: 0,
                        record_dword14: WMO_RENDERER_INDIRECT_STATE_DWORD,
                    });
                }
                None => {
                    self.render_state.insert(
                        state_key,
                        WmoRendererStateEntry {
                            key: state_key,
                            word: WMO_RENDERER_INDIRECT_STATE_QUERY_WORD,
                            state: WMO_RENDERER_INDIRECT_STATE_TYPE,
                        },
                    );
                    outcome.state_update = Some(WmoRendererStateUpdate {
                        query_word: WMO_RENDERER_INDIRECT_STATE_QUERY_WORD,
                        desired_state: WMO_RENDERER_INDIRECT_STATE_TYPE,
                        key: state_key,
                        entry_created: true,
                        previous_state: 0,
                        update_emitted: false,
                        record_byte10: 0,
                        record_dword14: 0,
                    });
                }
            }
        }
        if self.device_pending_commands != 0 {
            outcome.flush_called = true;
            self.device_flush_calls = self.device_flush_calls.wrapping_add(1);
        }
        outcome.prepare_called = true;
        self.device_prepare_calls = self.device_prepare_calls.wrapping_add(1);
        outcome.flush_calls = self.device_flush_calls;
        outcome.prepare_calls = self.device_prepare_calls;
        let cleanup_queued = match cleanup_token {
            Some(token) => self.queue_optional_resource(Some(token)),
            None => false,
        };
        outcome.execute = Some(WmoRendererExecuteIndirect {
            slot: WMO_RENDERER_D3D12_EXECUTE_INDIRECT_SLOT,
            signature_offset,
            command_signature,
            max_command_count,
            argument_buffer,
            argument_buffer_offset,
            count_buffer: 0,
            count_buffer_offset: 0,
            cleanup_token,
            cleanup_queued,
        });
        self.tls_guard_active = false;
        outcome.tls_guard_cleared = !self.tls_guard_active;
        outcome
    }

    /// Reproduce renderer vtable `+0x178` (`0x143480f60`): check
    /// enable/device, walk the object-pointer array until a null entry,
    /// update the ring block bit and state table (`query 0x202`, state
    /// `2`), build 16-byte vertex-buffer records from parallel
    /// offset/size/stride inputs, queue optional resources, and forward
    /// `IASetVertexBuffers` at command-list slot `+0x160`.
    pub fn dispatch_model_array_submit_full(
        &mut self,
        start_slot: u32,
        entries: &[WmoRendererModelArrayEntry],
    ) -> WmoRendererModelArrayOutcome {
        if !self.enabled || !self.device_present {
            return WmoRendererModelArrayOutcome {
                start_slot,
                ..WmoRendererModelArrayOutcome::default()
            };
        }
        let mut records = Vec::new();
        let mut state_updates = Vec::new();
        let mut queued_resources = Vec::new();
        let mut block_bit = 0u32;
        for entry in entries {
            if !entry.present {
                break;
            }
            block_bit = 1u32 << (self.batch_block_index & 31);
            self.batch_block_bits |= block_bit;
            if entry.object_state_byte == 0 {
                match self.render_state.get(&entry.state_key).copied() {
                    Some(existing) if existing.state == WMO_RENDERER_MODEL_ARRAY_STATE_TYPE => {}
                    Some(existing) => {
                        let previous = existing.state;
                        if let Some(table) = self.render_state.get_mut(&entry.state_key) {
                            table.state = WMO_RENDERER_MODEL_ARRAY_STATE_TYPE;
                        }
                        state_updates.push(WmoRendererStateUpdate {
                            query_word: WMO_RENDERER_MODEL_ARRAY_STATE_QUERY_WORD,
                            desired_state: WMO_RENDERER_MODEL_ARRAY_STATE_TYPE,
                            key: entry.state_key,
                            entry_created: false,
                            previous_state: previous,
                            update_emitted: true,
                            record_byte10: 0,
                            record_dword14: WMO_RENDERER_INDIRECT_STATE_DWORD,
                        });
                    }
                    None => {
                        self.render_state.insert(
                            entry.state_key,
                            WmoRendererStateEntry {
                                key: entry.state_key,
                                word: WMO_RENDERER_MODEL_ARRAY_STATE_QUERY_WORD,
                                state: WMO_RENDERER_MODEL_ARRAY_STATE_TYPE,
                            },
                        );
                        state_updates.push(WmoRendererStateUpdate {
                            query_word: WMO_RENDERER_MODEL_ARRAY_STATE_QUERY_WORD,
                            desired_state: WMO_RENDERER_MODEL_ARRAY_STATE_TYPE,
                            key: entry.state_key,
                            entry_created: true,
                            previous_state: 0,
                            update_emitted: false,
                            record_byte10: 0,
                            record_dword14: 0,
                        });
                    }
                }
            }
            records.push(WmoRendererVertexBufferView {
                buffer_location: entry
                    .buffer_base
                    .wrapping_add(u64::from(entry.buffer_offset)),
                size_in_bytes: entry.size_in_bytes,
                stride_in_bytes: entry.stride_in_bytes,
            });
            if let Some(token) = entry.optional_resource
                && self.queue_optional_resource(Some(token))
            {
                queued_resources.push(token);
            }
        }
        let processed_count = records.len() as u32;
        WmoRendererModelArrayOutcome {
            applied: true,
            start_slot,
            processed_count,
            block_bit,
            block_bits: self.batch_block_bits,
            state_updates,
            command_slot: WMO_RENDERER_D3D12_SET_VERTEX_BUFFERS_SLOT,
            records,
            queued_resources,
        }
    }

    /// Reproduce renderer vtable `+0x190` (`0x143480e10`): check
    /// enable/device/object, update the ring block bit, register the
    /// direct object state (`query 0x101`, desired state `1`), emit the
    /// index bind via helper `0x1434d8570` (slot `+0x158`
    /// `IASetIndexBuffer`), and queue the optional resource.
    pub fn dispatch_index_bind_full(
        &mut self,
        object: Option<&WmoRendererMaterialObject>,
        offset: u32,
        material_id: u32,
        index_flag: u8,
        state_key: u64,
        object_state_byte: u8,
    ) -> WmoRendererIndexBindOutcome {
        if !self.enabled || !self.device_present {
            return WmoRendererIndexBindOutcome::default();
        }
        let Some(object) = object else {
            return WmoRendererIndexBindOutcome::default();
        };
        let block_bit = 1u32 << (self.batch_block_index & 31);
        self.batch_block_bits |= block_bit;
        let mut state_update = None;
        if object_state_byte == 0 {
            match self.render_state.get(&state_key).copied() {
                Some(entry) if entry.state == WMO_RENDERER_INDEX_STATE_TYPE => {}
                Some(entry) => {
                    let previous = entry.state;
                    if let Some(entry) = self.render_state.get_mut(&state_key) {
                        entry.state = WMO_RENDERER_INDEX_STATE_TYPE;
                    }
                    state_update = Some(WmoRendererStateUpdate {
                        query_word: WMO_RENDERER_INDEX_STATE_QUERY_WORD,
                        desired_state: WMO_RENDERER_INDEX_STATE_TYPE,
                        key: state_key,
                        entry_created: false,
                        previous_state: previous,
                        update_emitted: true,
                        record_byte10: 0,
                        record_dword14: WMO_RENDERER_INDIRECT_STATE_DWORD,
                    });
                }
                None => {
                    self.render_state.insert(
                        state_key,
                        WmoRendererStateEntry {
                            key: state_key,
                            word: WMO_RENDERER_INDEX_STATE_QUERY_WORD,
                            state: WMO_RENDERER_INDEX_STATE_TYPE,
                        },
                    );
                    state_update = Some(WmoRendererStateUpdate {
                        query_word: WMO_RENDERER_INDEX_STATE_QUERY_WORD,
                        desired_state: WMO_RENDERER_INDEX_STATE_TYPE,
                        key: state_key,
                        entry_created: true,
                        previous_state: 0,
                        update_emitted: false,
                        record_byte10: 0,
                        record_dword14: 0,
                    });
                }
            }
        }
        let sub_index = if index_flag == 0 { 1 } else { 0 };
        let command_code = if index_flag == 0 { 0x39 } else { 0x2a };
        let command = WmoRendererMaterialBindCommand {
            slot: WMO_RENDERER_COMMAND_BIND_SLOT,
            address: object.base.wrapping_add(u64::from(offset)),
            material_id,
            sub_index,
            command_code,
        };
        let optional_resource_queued = self.queue_optional_resource(object.optional_resource);
        WmoRendererIndexBindOutcome {
            applied: true,
            block_bit,
            block_bits: self.batch_block_bits,
            state_update,
            command: Some(command),
            optional_resource_queued,
        }
    }

    /// Reproduce renderer vtable `+0x198` (`0x14347c840`): check
    /// enable/device, toggle the main-object byte at `+0x25c5`, update
    /// the ring block bit, update resource-table and state-table
    /// records for the 24-byte entry array, and emit
    /// `RSSetShadingRateImage` (slot `+0x270`) with entry 0's
    /// resolved resource or null.
    pub fn dispatch_shading_rate_image_full(
        &mut self,
        object_present: bool,
        entries: &[WmoRendererShadingRateEntry],
    ) -> WmoRendererShadingRateOutcome {
        if !self.enabled || !self.device_present {
            return WmoRendererShadingRateOutcome {
                frame_flag: self.shading_rate_enabled,
                ..WmoRendererShadingRateOutcome::default()
            };
        }
        if !object_present {
            self.shading_rate_enabled = false;
            return WmoRendererShadingRateOutcome {
                applied: true,
                frame_flag: false,
                command: Some(WmoRendererShadingRateImage {
                    slot: WMO_RENDERER_D3D12_RSSET_SHADING_RATE_IMAGE_SLOT,
                    resource: 0,
                }),
                ..WmoRendererShadingRateOutcome::default()
            };
        }
        self.shading_rate_enabled = true;
        let block_bit = 1u32 << (self.batch_block_index & 31);
        self.batch_block_bits |= block_bit;
        let mut resource_update = None;
        if let Some(entry0) = entries.first() {
            let combined = (u64::from(entry0.key_high) << 32) | u64::from(entry0.key_low);
            if combined != 0 && entry0.resource_pointer != 0 {
                match self.shading_resources.get(&combined).copied() {
                    None => {
                        self.shading_resources
                            .insert(combined, entry0.resource_pointer);
                        resource_update = Some(WmoRendererShadingResourceUpdate {
                            key: combined,
                            entry_created: true,
                            update_emitted: false,
                            previous_resource: 0,
                            new_resource: entry0.resource_pointer,
                            record: None,
                        });
                    }
                    Some(previous) if previous != entry0.resource_pointer => {
                        self.shading_resources
                            .insert(combined, entry0.resource_pointer);
                        resource_update = Some(WmoRendererShadingResourceUpdate {
                            key: combined,
                            entry_created: false,
                            update_emitted: true,
                            previous_resource: previous,
                            new_resource: entry0.resource_pointer,
                            record: Some(WmoRendererStateRecord {
                                key: previous,
                                qword8: entry0.resource_pointer,
                                byte10: WMO_RENDERER_SHADING_RESOURCE_RECORD_BYTE10,
                                byte11: WMO_RENDERER_SHADING_RESOURCE_RECORD_BYTE11,
                                byte12: WMO_RENDERER_SHADING_RESOURCE_RECORD_BYTE12,
                                dword14: WMO_RENDERER_INDIRECT_STATE_DWORD,
                            }),
                        });
                    }
                    Some(previous) => {
                        resource_update = Some(WmoRendererShadingResourceUpdate {
                            key: combined,
                            entry_created: false,
                            update_emitted: false,
                            previous_resource: previous,
                            new_resource: entry0.resource_pointer,
                            record: None,
                        });
                    }
                }
            }
        }
        let mut entry_updates = Vec::new();
        for (slot, entry) in entries.iter().enumerate() {
            if entry.state != 0 {
                continue;
            }
            let table_key = slot as u64;
            match self.shading_entries.get(&table_key).copied() {
                None => {
                    self.shading_entries.insert(
                        table_key,
                        WmoRendererStateEntry {
                            key: table_key,
                            word: WMO_RENDERER_SHADING_STATE_QUERY_WORD,
                            state: WMO_RENDERER_SHADING_STATE_TYPE,
                        },
                    );
                    entry_updates.push(WmoRendererShadingEntryUpdate {
                        slot: slot as u32,
                        entry_created: true,
                        update_emitted: false,
                        previous_state: 0,
                        new_state: WMO_RENDERER_SHADING_STATE_TYPE,
                        record: None,
                    });
                }
                Some(existing) if existing.state == WMO_RENDERER_SHADING_STATE_TYPE => {
                    entry_updates.push(WmoRendererShadingEntryUpdate {
                        slot: slot as u32,
                        entry_created: false,
                        update_emitted: false,
                        previous_state: existing.state,
                        new_state: existing.state,
                        record: None,
                    });
                }
                Some(existing) => {
                    let previous = existing.state;
                    if let Some(existing) = self.shading_entries.get_mut(&table_key) {
                        existing.state = WMO_RENDERER_SHADING_STATE_TYPE;
                    }
                    entry_updates.push(WmoRendererShadingEntryUpdate {
                        slot: slot as u32,
                        entry_created: false,
                        update_emitted: true,
                        previous_state: previous,
                        new_state: WMO_RENDERER_SHADING_STATE_TYPE,
                        record: Some(WmoRendererStateRecord {
                            key: entry.resource_pointer,
                            qword8: 0,
                            byte10: WMO_RENDERER_SHADING_ENTRY_RECORD_BYTE10,
                            byte11: previous,
                            byte12: WMO_RENDERER_SHADING_STATE_TYPE,
                            dword14: entry.value,
                        }),
                    });
                }
            }
        }
        let command_resource = match entries.first() {
            Some(entry0) if entry0.resource_pointer != 0 => entry0.resolved_resource,
            _ => 0,
        };
        WmoRendererShadingRateOutcome {
            applied: true,
            frame_flag: true,
            block_bit,
            block_bits: self.batch_block_bits,
            resource_update,
            entry_updates,
            command: Some(WmoRendererShadingRateImage {
                slot: WMO_RENDERER_D3D12_RSSET_SHADING_RATE_IMAGE_SLOT,
                resource: command_resource,
            }),
        }
    }

    /// Reproduce resource registration `0x1434cfd40` after the caller
    /// has resolved a COM `ID3D12Resource*`. Packs `GetDesc` fields and
    /// inserts an allocation node into the registry list selected by
    /// `node_status` (`0` -> list 0, non-zero -> list 1).
    pub fn register_resource(
        &mut self,
        com_resource: u64,
        desc: WmoRendererResourceDesc,
        allocation_size: u64,
        node_status: u8,
    ) -> WmoRendererResourceRegisterOutcome {
        self.resource_register_calls = self.resource_register_calls.wrapping_add(1);
        let mut outcome = WmoRendererResourceRegisterOutcome {
            function: WMO_RENDERER_RESOURCE_REGISTER_FN,
            registered: false,
            handle: None,
            entry: None,
            addref_retained: false,
            get_desc_slot: WMO_RENDERER_D3D12_RESOURCE_GET_DESC_SLOT,
            allocation_info_slot: WMO_RENDERER_D3D12_GET_RESOURCE_ALLOCATION_INFO_SLOT,
            allocation_first_subresource: WMO_RENDERER_RESOURCE_ALLOCATION_FIRST_SUBRESOURCE,
            allocation_num_subresources: WMO_RENDERER_RESOURCE_ALLOCATION_NUM_SUBRESOURCES,
            failure: None,
        };
        if com_resource == 0 {
            outcome.failure = Some(WmoRendererResourceFailure::NullResource);
            return outcome;
        }
        let Some(packed) = pinned_renderer_resource_pack_desc(&desc) else {
            outcome.failure = Some(WmoRendererResourceFailure::UnsupportedDimension(
                desc.dimension,
            ));
            return outcome;
        };
        let handle = self.next_resource_handle;
        self.next_resource_handle = self.next_resource_handle.wrapping_add(1);
        let list_index = u8::from(node_status != 0);
        let entry = WmoRendererResourceEntry {
            handle,
            com_resource,
            width_m1: packed.width_m1,
            height_m1: packed.height_m1,
            packed_desc: packed.packed,
            format_code: packed.format_code,
            flags_mask: packed.flags_mask,
            allocation_size,
            list_index,
            layout_index: 0,
            heap_pointer: 0,
        };
        self.resource_entries.insert(handle, entry);
        if list_index == 0 {
            self.resource_list0.insert(0, handle);
        } else {
            self.resource_list1.insert(0, handle);
        }
        self.resource_total_bytes = self.resource_total_bytes.wrapping_add(allocation_size);
        outcome.registered = true;
        outcome.handle = Some(handle);
        outcome.entry = Some(entry);
        outcome.addref_retained = true;
        outcome
    }

    /// Reproduce resource registry vtable slot `+0x00` (`0x1434cd320`)
    /// which registers an already-open COM resource pointer.
    pub fn register_existing_resource(
        &mut self,
        com_resource: u64,
        desc: WmoRendererResourceDesc,
        allocation_size: u64,
        node_status: u8,
    ) -> WmoRendererResourceRegisterOutcome {
        let mut outcome = self.register_resource(com_resource, desc, allocation_size, node_status);
        outcome.function = WMO_RENDERER_RESOURCE_REGISTER_EXISTING_FN;
        outcome
    }

    /// Reproduce resource registry vtable slot `+0x08` (`0x1434cd1c0`):
    /// `ID3D12Device::OpenSharedHandle` (`+0x100`) with the pinned
    /// `ID3D12Resource` IID, common registration, and release of the
    /// newly opened COM reference. Failure HRESULTs follow the pinned
    /// `GetDeviceRemovedReason` (`+0x128`) override and result-code
    /// classification.
    #[allow(clippy::too_many_arguments)]
    pub fn open_shared_resource(
        &mut self,
        shared_handle: u64,
        open_result: Result<u64, i32>,
        desc: Option<WmoRendererResourceDesc>,
        allocation_size: u64,
        node_status: u8,
        device_removed_reason: Option<i32>,
    ) -> WmoRendererResourceOpenOutcome {
        self.resource_open_calls = self.resource_open_calls.wrapping_add(1);
        match open_result {
            Ok(com_resource) => {
                let registration = self.register_resource(
                    com_resource,
                    desc.unwrap_or_default(),
                    allocation_size,
                    node_status,
                );
                let registered = registration.registered;
                WmoRendererResourceOpenOutcome {
                    function: WMO_RENDERER_RESOURCE_OPEN_SHARED_FN,
                    result_code: if registered {
                        0
                    } else {
                        WMO_RENDERER_RESOURCE_CODE_FAIL
                    },
                    hresult: if registered {
                        0
                    } else {
                        WMO_RENDERER_HRESULT_FAIL
                    },
                    shared_handle,
                    handle: registration.handle,
                    entry: registration.entry,
                    open_handle_slot: WMO_RENDERER_D3D12_OPEN_SHARED_HANDLE_SLOT,
                    device_removed_reason_queried: false,
                    device_removed_reason: None,
                    release_opened_called: true,
                    registration: Some(registration),
                }
            }
            Err(hresult) => {
                let (code, effective, queried) =
                    pinned_renderer_open_shared_error_code(hresult, device_removed_reason);
                WmoRendererResourceOpenOutcome {
                    function: WMO_RENDERER_RESOURCE_OPEN_SHARED_FN,
                    result_code: code,
                    hresult: effective,
                    shared_handle,
                    handle: None,
                    entry: None,
                    open_handle_slot: WMO_RENDERER_D3D12_OPEN_SHARED_HANDLE_SLOT,
                    device_removed_reason_queried: queried,
                    device_removed_reason: if queried { device_removed_reason } else { None },
                    release_opened_called: false,
                    registration: None,
                }
            }
        }
    }

    /// Reproduce placed-resource wrapper `0x1434cd400`:
    /// allocate an entry, pack the compact key (`0x1434a58f0`), convert
    /// the descriptor (`0x1434c1880`), derive the initial resource state
    /// (`0x1434c1a30`), build the optional `D3D12_CLEAR_VALUE`, call
    /// `ID3D12Device::CreatePlacedResource` (`+0xe8`), and store the
    /// resulting COM pointer, layout index, and heap allocator pointer.
    #[allow(clippy::too_many_arguments)]
    pub fn create_placed_resource(
        &mut self,
        desc: WmoRendererGameResourceDesc,
        initial_state_selector: u8,
        heap_com: u64,
        heap_offset: u64,
        heap_reference: u64,
        create_result: Result<u64, i32>,
        device_removed_reason: Option<i32>,
    ) -> WmoRendererPlacedResourceOutcome {
        self.placed_resource_calls = self.placed_resource_calls.wrapping_add(1);
        let packed = pinned_renderer_placed_pack(&desc);
        let conversion = pinned_renderer_placed_convert(&desc);
        let initial_state =
            pinned_renderer_flush_selector_mask(initial_state_selector, desc.format_code);
        let failure = if desc.dimension_code > 8 {
            Some(WmoRendererResourceFailure::UnsupportedDimensionCode(
                desc.dimension_code,
            ))
        } else if usize::from(desc.format_code) >= WMO_RENDERER_PLACED_FORMAT_TABLE_LEN {
            Some(WmoRendererResourceFailure::UnsupportedFormatCode(
                desc.format_code,
            ))
        } else if conversion.is_none() {
            Some(WmoRendererResourceFailure::UnsupportedLayoutIndex(
                desc.layout_index(),
            ))
        } else {
            None
        };
        let clear_value = if failure.is_none() && desc.flags & 4 != 0 {
            pinned_renderer_placed_format_clear(desc.format_code).map(|format| {
                if pinned_renderer_format_has_depth_stencil(desc.format_code) {
                    let mut data = [0u8; 16];
                    data[..4].copy_from_slice(&desc.clear_data[..4]);
                    data[4] = desc.clear_data[4];
                    WmoRendererClearValue {
                        format,
                        kind: WmoRendererClearValueKind::DepthStencil,
                        data,
                    }
                } else {
                    WmoRendererClearValue {
                        format,
                        kind: WmoRendererClearValueKind::Color,
                        data: desc.clear_data,
                    }
                }
            })
        } else {
            None
        };
        let mut outcome = WmoRendererPlacedResourceOutcome {
            function: WMO_RENDERER_RESOURCE_PLACED_FN,
            vtable_entry: WMO_RENDERER_RESOURCE_PLACED_VTABLE_ENTRY,
            create_placed_slot: WMO_RENDERER_D3D12_CREATE_PLACED_RESOURCE_SLOT,
            result_code: 0,
            hresult: 0,
            created: false,
            cleanup_called: false,
            handle: None,
            entry: None,
            packed: Some(packed),
            conversion,
            initial_state,
            clear_value,
            heap_com,
            heap_offset,
            heap_pointer: heap_reference.wrapping_add(0x18),
            device_removed_reason_queried: false,
            device_removed_reason: None,
            failure,
        };
        if outcome.failure.is_some() {
            return outcome;
        }
        match create_result {
            Ok(com_resource) => {
                let handle = self.next_resource_handle;
                self.next_resource_handle = self.next_resource_handle.wrapping_add(1);
                let entry = WmoRendererResourceEntry {
                    handle,
                    com_resource,
                    width_m1: packed.width_m1,
                    height_m1: packed.height_m1,
                    packed_desc: packed.packed,
                    format_code: packed.format_code,
                    flags_mask: packed.flags_mask,
                    allocation_size: 0,
                    list_index: 0,
                    layout_index: desc.layout_index(),
                    heap_pointer: outcome.heap_pointer,
                };
                self.resource_entries.insert(handle, entry);
                outcome.created = true;
                outcome.handle = Some(handle);
                outcome.entry = Some(entry);
            }
            Err(hresult) => {
                let (code, effective, queried) =
                    pinned_renderer_resource_error_code(hresult, device_removed_reason);
                outcome.result_code = code;
                outcome.hresult = effective;
                outcome.cleanup_called = (code & 0xff) != 0;
                outcome.device_removed_reason_queried = queried;
                outcome.device_removed_reason = if queried { device_removed_reason } else { None };
            }
        }
        outcome
    }

    /// Reproduce companion resource registration `0x1434cd340` /
    /// `0x1434cffd0`: pack the game descriptor, convert it, derive
    /// initial state and clear value, create a committed resource
    /// (`+0xd8`) when input byte `+0x40 == 0` or a reserved resource
    /// (`+0xf0`) otherwise, optionally register the resource/view table
    /// entry through manager `+0x90` slot `+0x170`, query allocation
    /// size (`+0xc8`), and insert the allocation node into registry
    /// `+0x788` list 0.
    #[allow(clippy::too_many_arguments)]
    pub fn create_companion_resource(
        &mut self,
        desc: WmoRendererGameResourceDesc,
        initial_state_selector: u8,
        allocation_size: u64,
        create_result: Result<u64, i32>,
        device_removed_reason: Option<i32>,
    ) -> WmoRendererCompanionResourceOutcome {
        self.companion_resource_calls = self.companion_resource_calls.wrapping_add(1);
        let packed = pinned_renderer_placed_pack(&desc);
        let conversion = pinned_renderer_placed_convert(&desc);
        let initial_state =
            pinned_renderer_flush_selector_mask(initial_state_selector, desc.format_code);
        let creation_path = if desc.layout_selector == 0 {
            WmoRendererResourceCreationPath::Committed
        } else {
            WmoRendererResourceCreationPath::Reserved
        };
        let creation_slot = match creation_path {
            WmoRendererResourceCreationPath::Committed => {
                WMO_RENDERER_D3D12_CREATE_COMMITTED_RESOURCE_SLOT
            }
            WmoRendererResourceCreationPath::Reserved => {
                WMO_RENDERER_D3D12_CREATE_RESERVED_RESOURCE_SLOT
            }
        };
        let heap_properties = match creation_path {
            WmoRendererResourceCreationPath::Committed => Some(WmoRendererHeapProperties {
                heap_type: WMO_RENDERER_D3D12_HEAP_TYPE_DEFAULT,
                cpu_page_property: 0,
                memory_pool_preference: 0,
                creation_node_mask: 1,
                visible_node_mask: 1,
            }),
            WmoRendererResourceCreationPath::Reserved => None,
        };
        let heap_flags = if matches!(creation_path, WmoRendererResourceCreationPath::Committed) {
            pinned_renderer_companion_heap_flags(desc.flags, self.manager_c0_nonzero)
        } else {
            0
        };
        let failure = if desc.dimension_code > 8 {
            Some(WmoRendererResourceFailure::UnsupportedDimensionCode(
                desc.dimension_code,
            ))
        } else if usize::from(desc.format_code) >= WMO_RENDERER_PLACED_FORMAT_TABLE_LEN {
            Some(WmoRendererResourceFailure::UnsupportedFormatCode(
                desc.format_code,
            ))
        } else if conversion.is_none() {
            Some(WmoRendererResourceFailure::UnsupportedLayoutIndex(
                desc.layout_index(),
            ))
        } else if desc.byte_1 >= WMO_RENDERER_COMPANION_VIEW_TABLE_LEN as u8 {
            Some(WmoRendererResourceFailure::UnsupportedViewIndex(
                desc.byte_1,
            ))
        } else {
            None
        };
        let clear_value = if failure.is_none() && desc.flags & 4 != 0 {
            pinned_renderer_placed_format_clear(desc.format_code).map(|format| {
                if pinned_renderer_format_has_depth_stencil(desc.format_code) {
                    let mut data = [0u8; 16];
                    data[..4].copy_from_slice(&desc.clear_data[..4]);
                    data[4] = desc.clear_data[4];
                    WmoRendererClearValue {
                        format,
                        kind: WmoRendererClearValueKind::DepthStencil,
                        data,
                    }
                } else {
                    WmoRendererClearValue {
                        format,
                        kind: WmoRendererClearValueKind::Color,
                        data: desc.clear_data,
                    }
                }
            })
        } else {
            None
        };
        let view_table_value = pinned_renderer_companion_view_value(desc.byte_1).unwrap_or(0);
        let mut outcome = WmoRendererCompanionResourceOutcome {
            function: WMO_RENDERER_RESOURCE_COMPANION_FN,
            body_function: WMO_RENDERER_RESOURCE_COMPANION_BODY_FN,
            vtable_entry: WMO_RENDERER_RESOURCE_COMPANION_VTABLE_ENTRY,
            creation_path,
            creation_slot,
            heap_properties,
            heap_flags,
            result_code: 0,
            hresult: 0,
            created: false,
            cleanup_called: false,
            handle: None,
            entry: None,
            packed: Some(packed),
            conversion,
            initial_state,
            clear_value,
            allocation_size,
            allocation_info_slot: WMO_RENDERER_D3D12_GET_RESOURCE_ALLOCATION_INFO_SLOT,
            view_index: desc.byte_1,
            view_table_value,
            view_object_present: self.view_object_present,
            view_registration_called: false,
            view_slot: WMO_RENDERER_COMPANION_VIEW_SLOT,
            device_removed_reason_queried: false,
            device_removed_reason: None,
            failure,
        };
        if outcome.failure.is_some() {
            return outcome;
        }
        match create_result {
            Ok(com_resource) => {
                let handle = self.next_resource_handle;
                self.next_resource_handle = self.next_resource_handle.wrapping_add(1);
                let entry = WmoRendererResourceEntry {
                    handle,
                    com_resource,
                    width_m1: packed.width_m1,
                    height_m1: packed.height_m1,
                    packed_desc: packed.packed,
                    format_code: packed.format_code,
                    flags_mask: packed.flags_mask,
                    allocation_size,
                    list_index: 0,
                    layout_index: desc.layout_index(),
                    heap_pointer: handle.wrapping_add(0x20),
                };
                self.resource_entries.insert(handle, entry);
                self.resource_list0.insert(0, handle);
                self.resource_total_bytes = self.resource_total_bytes.wrapping_add(allocation_size);
                outcome.created = true;
                outcome.handle = Some(handle);
                outcome.entry = Some(entry);
                outcome.view_registration_called = desc.byte_1 != 5 && self.view_object_present;
            }
            Err(hresult) => {
                let (code, effective, queried) =
                    pinned_renderer_resource_error_code(hresult, device_removed_reason);
                outcome.result_code = code;
                outcome.hresult = effective;
                outcome.cleanup_called = (code & 0xff) != 0;
                outcome.device_removed_reason_queried = queried;
                outcome.device_removed_reason = if queried { device_removed_reason } else { None };
            }
        }
        outcome
    }

    /// Reproduce renderer vtable `+0x140` (`0x143481a50`): emit the
    /// `0x03/0x80/0x80` state record with key `opt object+0x10` into the
    /// device `+0x40` table (`0x1434ec9d0`).
    #[must_use]
    pub fn record_device_state_8003(&self, key: u64) -> Option<WmoRendererStateRecord> {
        self.device_present.then_some(WmoRendererStateRecord {
            key,
            qword8: 0,
            byte10: WMO_RENDERER_DEVICE_STATE_8003_BYTE10,
            byte11: WMO_RENDERER_DEVICE_STATE_BYTE11,
            byte12: WMO_RENDERER_DEVICE_STATE_BYTE12,
            dword14: WMO_RENDERER_INDIRECT_STATE_DWORD,
        })
    }

    /// Reproduce renderer vtable `+0x148` (`0x143481ac0`): emit the
    /// `0x07/0x80/0x80` state record with key
    /// `[[object+0x28]]` into the device `+0x40` table.
    #[must_use]
    pub fn record_device_state_8007(&self, key: u64) -> Option<WmoRendererStateRecord> {
        self.device_present.then_some(WmoRendererStateRecord {
            key,
            qword8: 0,
            byte10: WMO_RENDERER_DEVICE_STATE_8007_BYTE10,
            byte11: WMO_RENDERER_DEVICE_STATE_BYTE11,
            byte12: WMO_RENDERER_DEVICE_STATE_BYTE12,
            dword14: WMO_RENDERER_INDIRECT_STATE_DWORD,
        })
    }

    /// Emit both `+0x140`/`+0x148` device state records with supplied keys.
    #[must_use]
    pub fn record_device_state_slots(
        &self,
        key_8003: u64,
        key_8007: u64,
    ) -> WmoRendererDeviceStateOutcome {
        WmoRendererDeviceStateOutcome {
            slot_8003: WMO_RENDERER_SLOT_DEVICE_STATE_8003,
            record_8003: self.record_device_state_8003(key_8003),
            slot_8007: WMO_RENDERER_SLOT_DEVICE_STATE_8007,
            record_8007: self.record_device_state_8007(key_8007),
        }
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

    /// Reproduce device pending-command flush `0x1434de7d0`: convert
    /// 24-byte pending entries into 32-byte command records, queue
    /// optional resources, call command-list slot `+0xd0`, and clear
    /// device pending count.
    pub fn flush_device_pending(
        &mut self,
        entries: &[WmoRendererPendingCommand],
    ) -> WmoRendererDeviceFlushOutcome {
        let mut records = Vec::new();
        let mut skipped_types = 0u32;
        let mut queued = Vec::new();
        for entry in entries {
            let lookup_a = WMO_RENDERER_FLUSH_LOOKUP_TABLE
                .get(usize::from(entry.selector_a))
                .copied()
                .unwrap_or(0);
            let lookup_b = WMO_RENDERER_FLUSH_LOOKUP_TABLE
                .get(usize::from(entry.selector_b))
                .copied()
                .unwrap_or(0);
            match entry.command_type {
                0..=2 => {
                    let object = entry.object.unwrap_or_default();
                    let opcode = WMO_RENDERER_FLUSH_TYPE_TABLE
                        .get(usize::from(entry.command_type))
                        .copied()
                        .unwrap_or(0);
                    records.push(WmoRendererFlushRecord {
                        word0: u64::from(opcode) << 32,
                        word8: object.handle,
                        word16: 0xffff_ffff | (u64::from(lookup_a) << 32),
                        word24: lookup_b,
                        word28: 0,
                    });
                    if self.queue_optional_resource(object.resource58) {
                        queued.push(object.resource58.unwrap_or(0));
                    }
                }
                3 => {
                    let object = entry.object.unwrap_or_default();
                    records.push(WmoRendererFlushRecord {
                        word0: 2,
                        word8: object.handle,
                        ..WmoRendererFlushRecord::default()
                    });
                    if self.queue_optional_resource(object.resource58) {
                        queued.push(object.resource58.unwrap_or(0));
                    }
                }
                4..=6 => {
                    let object = entry.object.unwrap_or_default();
                    let context = ((object.field14 >> 4) & 0xff) as u8;
                    let mask_a = pinned_renderer_flush_selector_mask(entry.selector_a, context);
                    let mask_b = pinned_renderer_flush_selector_mask(entry.selector_b, context);
                    let opcode = WMO_RENDERER_FLUSH_TYPE_TABLE
                        .get(usize::from(entry.command_type))
                        .copied()
                        .unwrap_or(0);
                    records.push(WmoRendererFlushRecord {
                        word0: u64::from(opcode) << 32,
                        word8: object.handle,
                        word16: u64::from(entry.flags) | (u64::from(mask_a) << 32),
                        word24: mask_b,
                        word28: 0,
                    });
                    if self.queue_optional_resource(object.resource60) {
                        queued.push(object.resource60.unwrap_or(0));
                    }
                }
                7 => {
                    let object = entry.object.unwrap_or_default();
                    records.push(WmoRendererFlushRecord {
                        word0: 2,
                        word8: object.handle,
                        ..WmoRendererFlushRecord::default()
                    });
                    if self.queue_optional_resource(object.resource60) {
                        queued.push(object.resource60.unwrap_or(0));
                    }
                }
                8 => {
                    let object = entry.object.unwrap_or_default();
                    let context = ((object.field1c >> 4) & 0xff) as u8;
                    let mask_a = pinned_renderer_flush_selector_mask(entry.selector_a, context);
                    let mask_b = pinned_renderer_flush_selector_mask(entry.selector_b, context);
                    records.push(WmoRendererFlushRecord {
                        word0: 0,
                        word8: object.field10,
                        word16: u64::from(object.field24) | (u64::from(mask_a) << 32),
                        word24: mask_b,
                        word28: 0,
                    });
                    if self.queue_optional_resource(object.resource28) {
                        queued.push(object.resource28.unwrap_or(0));
                    }
                }
                9..=12 => {
                    let first = entry.object.unwrap_or_default();
                    let second = entry.second.unwrap_or_default();
                    records.push(WmoRendererFlushRecord {
                        word0: 1,
                        word8: first.handle,
                        word16: second.handle,
                        ..WmoRendererFlushRecord::default()
                    });
                    let (first_res, second_res) = match entry.command_type {
                        9 => (first.resource58, second.resource58),
                        10 => (first.resource58, second.resource60),
                        11 => (first.resource60, second.resource58),
                        _ => (first.resource60, second.resource60),
                    };
                    if self.queue_optional_resource(first_res) {
                        queued.push(first_res.unwrap_or(0));
                    }
                    if self.queue_optional_resource(second_res) {
                        queued.push(second_res.unwrap_or(0));
                    }
                }
                _ => {
                    skipped_types = skipped_types.wrapping_add(1);
                }
            }
        }
        self.device_pending_commands = 0;
        let barriers = records
            .iter()
            .filter_map(WmoRendererFlushRecord::barrier)
            .collect();
        WmoRendererDeviceFlushOutcome {
            input_count: entries.len() as u32,
            emitted_count: records.len() as u32,
            skipped_types,
            command_list_slot: WMO_RENDERER_COMMAND_FLUSH_SLOT,
            records,
            barriers,
            queue_items: self.queue.items.clone(),
            queue_capacity: self.queue.capacity,
            queue_grow_count: self.queue.grow_count,
            pending_cleared: true,
        }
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

impl WmoRendererFenceSyncState {
    /// Reproduce `0x1434e2610`: pre-check through `0x1434e2360`,
    /// increment sequence, notify callback slot, read completed value,
    /// release pool entry, `ID3D12CommandQueue::Signal` (`+0x70`),
    /// `ID3D12Fence::SetEventOnCompletion` (`+0x48`), event wait with
    /// `INFINITE`, and second pool release.
    #[must_use]
    pub fn sync(&mut self, input: WmoRendererFenceSyncInput) -> WmoRendererFenceSyncOutcome {
        let sequence_before = self.sequence;
        let mut outcome = WmoRendererFenceSyncOutcome {
            function: WMO_RENDERER_FENCE_SYNC_FN,
            prepare_function: WMO_RENDERER_FENCE_PREPARE_FN,
            precheck_called: true,
            sequence_before,
            sequence_after: sequence_before,
            completed_value: input.completed_value,
            signal_slot: WMO_RENDERER_QUEUE_SIGNAL_SLOT,
            fence_slot: WMO_RENDERER_FENCE_SET_EVENT_SLOT,
            event_handle: input.event_handle,
            wait_timeout: WMO_RENDERER_FENCE_WAIT_TIMEOUT_INFINITE,
            ..WmoRendererFenceSyncOutcome::default()
        };
        if self.status_hresult < 0 {
            let (code, effective, queried) = pinned_renderer_resource_error_code(
                self.status_hresult,
                input.device_removed_reason,
            );
            outcome.precheck_result_code = code;
            outcome.precheck_hresult = effective;
            outcome.result_code = code;
            outcome.hresult = effective;
            outcome.device_removed_reason_queried = queried;
            return outcome;
        }
        self.sequence = self.sequence.wrapping_add(1);
        let sequence = self.sequence;
        outcome.sequence_after = sequence;
        if self.callback_pending {
            outcome.callback_sequence = Some(sequence);
        }
        outcome.pool_release_completed_called = true;
        outcome.pool_release_completed_value = input.completed_value;
        outcome.signal_called = true;
        outcome.signal_value = sequence;
        if input.signal_hresult < 0 {
            let (code, effective, queried) = pinned_renderer_resource_error_code(
                input.signal_hresult,
                input.device_removed_reason,
            );
            outcome.result_code = code;
            outcome.hresult = effective;
            outcome.device_removed_reason_queried = queried;
            return outcome;
        }
        outcome.set_event_called = true;
        if input.fence_hresult < 0 {
            let (code, effective, queried) = pinned_renderer_resource_error_code(
                input.fence_hresult,
                input.device_removed_reason,
            );
            outcome.result_code = code;
            outcome.hresult = effective;
            outcome.device_removed_reason_queried = queried;
            return outcome;
        }
        outcome.event_wait_called = true;
        outcome.pool_release_sequence_called = true;
        outcome.pool_release_sequence_value = sequence;
        outcome.success = true;
        outcome.result_code = 0;
        outcome.hresult = 0;
        outcome
    }
}

impl WmoRendererDevicePrepareState {
    fn mask_metrics(&self, mask: u64) -> (u32, u32) {
        let mut sum = 0u32;
        let mut max_value = 0u32;
        for index in 0..64u32 {
            if mask & (1u64 << index) == 0 {
                continue;
            }
            let entry = self
                .entries
                .get(index as usize)
                .copied()
                .unwrap_or_default();
            if entry.table_indexed {
                let count = self.counts.get(index as usize).copied().unwrap_or_default();
                sum = sum.wrapping_add(count.count.max(1));
                max_value = max_value.max(count.base);
            } else {
                sum = sum.wrapping_add(entry.descriptor_count);
            }
        }
        (sum, max_value)
    }

    fn ring_commit(ring: &mut WmoRendererDescriptorRing, count: u32, mode: u8) -> bool {
        let available = if ring.page_present {
            ring.page_capacity.wrapping_sub(ring.page_used)
        } else {
            0
        };
        if !ring.page_present || available < count {
            if ring.page_present {
                ring.page_present = false;
                ring.page_capacity = 0;
                ring.page_used = 0;
                ring.page_offset = 0;
            }
            if !ring.page_present {
                if mode != 0 {
                    return false;
                }
                let capacity = if ring.page_alloc_unit == 0 {
                    count
                } else {
                    let unit = ring.page_alloc_unit;
                    count
                        .wrapping_add(unit - 1)
                        .wrapping_div(unit)
                        .wrapping_mul(unit)
                };
                ring.page_present = true;
                ring.page_capacity = capacity;
                ring.page_used = 0;
                ring.page_offset = 0;
                ring.dirty = true;
            }
        }
        ring.page_present && ring.page_capacity.wrapping_sub(ring.page_used) >= count
    }

    /// Reproduce descriptor flush helper `0x1434e36f0` for one pending
    /// metadata index: copy descriptors into the ring page
    /// (`ID3D12Device::CopyDescriptors`, slot `+0xb8`) and bind the
    /// root descriptor table (`SetGraphicsRootDescriptorTable`, slot
    /// `+0x100`).
    pub fn flush_descriptor_index(&mut self, index: u32) -> WmoRendererDescriptorFlush {
        let entry = self
            .entries
            .get(index as usize)
            .copied()
            .unwrap_or_default();
        let ring_index = if entry.ring_selector == 3 { 0 } else { 1 };
        let mut r15 = 0u32;
        let mut count = entry.descriptor_count;
        if entry.table_indexed {
            let row = self.counts.get(index as usize).copied().unwrap_or_default();
            if row.count == 0 {
                if self.flags & 1 == 0 {
                    return WmoRendererDescriptorFlush {
                        index,
                        ring: ring_index as u8,
                        skipped: true,
                        ..WmoRendererDescriptorFlush::default()
                    };
                }
                count = 1;
            } else {
                let ring = &self.rings[ring_index];
                let used = if ring.page_present {
                    ring.page_used.wrapping_add(ring.page_offset)
                } else {
                    0
                };
                r15 = row.base.min(used);
                count = row.base.wrapping_sub(r15).wrapping_add(row.count);
            }
        }
        let ring = &mut self.rings[ring_index];
        if !Self::ring_commit(ring, count, 1) {
            return WmoRendererDescriptorFlush {
                index,
                ring: ring_index as u8,
                count,
                source_start_index: entry.source_base_index.wrapping_add(r15),
                failed: true,
                ..WmoRendererDescriptorFlush::default()
            };
        }
        let used_before = ring.page_used;
        let stride = ring.descriptor_stride;
        let dst_offset = u64::from(used_before).wrapping_mul(u64::from(stride));
        let dst_cpu_handle = ring.page_cpu_base.wrapping_add(dst_offset);
        let gpu_handle = ring
            .page_gpu_base
            .wrapping_add(dst_offset)
            .wrapping_sub(u64::from(r15.wrapping_mul(stride)));
        ring.page_used = used_before.wrapping_add(count);
        let source_start_index = entry.source_base_index.wrapping_add(r15);
        WmoRendererDescriptorFlush {
            index,
            ring: ring_index as u8,
            count,
            source_start_index,
            copy_descriptors: WmoRendererCopyDescriptors {
                slot: WMO_RENDERER_D3D12_COPY_DESCRIPTORS_SLOT,
                dst_range_count: 1,
                dst_cpu_handle,
                dst_range_size: count,
                src_range_count: count,
                source_start_index,
                heap_type: ring.heap_type,
                descriptor_stride: stride,
            },
            set_root_descriptor_table: WmoRendererSetGraphicsRootDescriptorTable {
                slot: WMO_RENDERER_D3D12_SET_ROOT_DESCRIPTOR_TABLE_SLOT,
                root_index: index,
                gpu_handle,
            },
            skipped: false,
            failed: false,
        }
    }

    /// Reproduce the descriptor flush failure/retry path: first
    /// `flush_descriptor_index` attempt; on failure call fence sync
    /// `0x1434e2610`, optionally install a reclaimed page, and retry the
    /// flush exactly once. A second failure records the fatal path
    /// (`0x1434e38c0`). Source handle lookup uses the `P+0x50` qword
    /// handle array indexed by the flush source start.
    #[must_use]
    pub fn flush_descriptor_index_with_fence(
        &mut self,
        index: u32,
        fence: &mut WmoRendererFenceSyncState,
        input: WmoRendererFenceSyncInput,
        source_handles: &[u64],
        reclaimed_page: WmoRendererReclaimedDescriptorPage,
    ) -> WmoRendererDescriptorRetryOutcome {
        let first = self.flush_descriptor_index(index);
        if !first.failed {
            let source_handle = source_handles
                .get(first.source_start_index as usize)
                .copied();
            return WmoRendererDescriptorRetryOutcome {
                first_failed: false,
                fence_sync: None,
                reclaimed_page_applied: false,
                retry_failed: false,
                fatal_called: false,
                final_flush: first,
                source_handle,
            };
        }
        let sync = fence.sync(input);
        let mut reclaimed_page_applied = false;
        if sync.success && reclaimed_page.present {
            let ring = &mut self.rings[first.ring as usize];
            ring.page_present = true;
            ring.page_capacity = reclaimed_page.capacity;
            ring.page_used = 0;
            ring.page_offset = reclaimed_page.page_offset;
            ring.page_cpu_base = reclaimed_page.page_cpu_base;
            ring.page_gpu_base = reclaimed_page.page_gpu_base;
            ring.heap_type = reclaimed_page.heap_type;
            ring.descriptor_stride = reclaimed_page.descriptor_stride;
            ring.dirty = true;
            reclaimed_page_applied = true;
        }
        let retry = self.flush_descriptor_index(index);
        let source_handle = if retry.failed {
            None
        } else {
            source_handles
                .get(retry.source_start_index as usize)
                .copied()
        };
        WmoRendererDescriptorRetryOutcome {
            first_failed: true,
            fence_sync: Some(sync),
            reclaimed_page_applied,
            retry_failed: retry.failed,
            fatal_called: retry.failed,
            final_flush: retry,
            source_handle,
        }
    }

    /// Reproduce device descriptor prepare `0x1434e2e00': process both
    /// descriptor rings, emit `SetDescriptorHeaps` (`+0xe0`) when a
    /// ring is dirty, flush pending descriptor indices, and commit the
    /// active mask.
    pub fn prepare(&mut self) -> WmoRendererDevicePrepareOutcome {
        let active_before = self.active_mask;
        let initial_flags = self.flags;
        let mut commits = Vec::new();
        for ring_index in 0..2usize {
            let ring_mask = if ring_index == 0 {
                self.ring0_mask
            } else {
                self.ring1_mask
            };
            if self.rings[ring_index].skip {
                continue;
            }
            let requested = ring_mask & self.pending_mask;
            let (sum_req, max_req) = self.mask_metrics(requested);
            let mut skip_ring = false;
            if !self.rings[ring_index].dirty {
                let used = if self.rings[ring_index].page_present {
                    self.rings[ring_index]
                        .page_used
                        .wrapping_add(self.rings[ring_index].page_offset)
                } else {
                    0
                };
                let extra = max_req.saturating_sub(used);
                let need = extra.wrapping_add(sum_req);
                if need != 0 {
                    let returned = Self::ring_commit(&mut self.rings[ring_index], need, 1);
                    commits.push(WmoRendererDescriptorCommit {
                        ring: ring_index as u8,
                        count: need,
                        mode: 1,
                        returned,
                    });
                    if returned {
                        skip_ring = true;
                    }
                }
            }
            if !skip_ring {
                let active_requested = ring_mask & self.active_mask;
                self.pending_mask |= active_requested;
                let pending_ring_mask = ring_mask & self.pending_mask;
                let (sum_act, max_act) = self.mask_metrics(pending_ring_mask);
                let count = sum_act.wrapping_add(max_act).max(1);
                let returned = Self::ring_commit(&mut self.rings[ring_index], count, 0);
                commits.push(WmoRendererDescriptorCommit {
                    ring: ring_index as u8,
                    count,
                    mode: 0,
                    returned,
                });
            }
        }
        let mut set_descriptor_heaps = None;
        if self.rings[0].dirty || self.rings[1].dirty {
            set_descriptor_heaps = Some(WmoRendererSetDescriptorHeaps {
                slot: WMO_RENDERER_D3D12_SET_DESCRIPTOR_HEAPS_SLOT,
                count: 2,
                heaps: vec![self.rings[1].heap_handle, self.rings[0].heap_handle],
            });
            self.rings[0].dirty = false;
            self.rings[1].dirty = false;
            self.flags |= 1;
        }
        let mut flushed = Vec::new();
        let mut flushes = Vec::new();
        let mut pending = self.pending_mask;
        while pending != 0 {
            let index = pending.trailing_zeros();
            pending &= pending - 1;
            flushed.push(index);
            flushes.push(self.flush_descriptor_index(index));
        }
        self.active_mask |= self.pending_mask;
        let flag_was_set = self.flags & 1 != 0;
        self.flags &= !1;
        self.pending_mask = 0;
        WmoRendererDevicePrepareOutcome {
            ring_commits: commits,
            set_descriptor_heaps,
            flushed_indices: flushed,
            flushes,
            active_mask_before: active_before,
            active_mask_after: self.active_mask,
            pending_mask_after: self.pending_mask,
            flags_after: self.flags,
            descriptor_heap_flag_set: initial_flags & 1 == 0 && flag_was_set,
            descriptor_heap_flag_cleared: flag_was_set,
        }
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

    #[test]
    fn device_flush_converts_pending_commands_and_queues_resources() {
        let obj = WmoRendererPendingObject {
            handle: 0x1111,
            field10: 0x2222,
            field14: 0x830,
            field1c: 0x140,
            field24: 0x3333,
            resource28: Some(0x28),
            resource58: Some(0x58),
            resource60: Some(0x60),
        };
        let second = WmoRendererPendingObject {
            handle: 0x4444,
            resource58: Some(0x158),
            resource60: Some(0x160),
            ..WmoRendererPendingObject::default()
        };
        let entries = [
            WmoRendererPendingCommand {
                object: Some(obj),
                second: None,
                command_type: 2,
                selector_a: 1,
                selector_b: 0x0e,
                flags: 0,
            },
            WmoRendererPendingCommand {
                object: Some(obj),
                second: None,
                command_type: 3,
                selector_a: 0,
                selector_b: 0,
                flags: 0,
            },
            WmoRendererPendingCommand {
                object: Some(obj),
                second: None,
                command_type: 5,
                selector_a: 13,
                selector_b: 21,
                flags: 0xabcd,
            },
            WmoRendererPendingCommand {
                object: Some(obj),
                second: None,
                command_type: 7,
                selector_a: 0,
                selector_b: 0,
                flags: 0,
            },
            WmoRendererPendingCommand {
                object: Some(obj),
                second: None,
                command_type: 8,
                selector_a: 11,
                selector_b: 19,
                flags: 0,
            },
            WmoRendererPendingCommand {
                object: Some(obj),
                second: Some(second),
                command_type: 11,
                selector_a: 0,
                selector_b: 0,
                flags: 0,
            },
            WmoRendererPendingCommand {
                object: Some(obj),
                second: Some(second),
                command_type: 12,
                selector_a: 0,
                selector_b: 0,
                flags: 0,
            },
            WmoRendererPendingCommand {
                command_type: 13,
                ..WmoRendererPendingCommand::default()
            },
        ];
        let queue_tokens = [0x28u64, 0x58, 0x60, 0x158, 0x160];
        let resources = queue_tokens.into_iter().map(|token| (token, true));
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, resources);
        state.device_pending_commands = 8;
        let outcome = state.flush_device_pending(&entries);
        assert_eq!(outcome.input_count, 8);
        assert_eq!(outcome.emitted_count, 7);
        assert_eq!(outcome.skipped_types, 1);
        assert_eq!(outcome.command_list_slot, 0xd0);
        assert!(outcome.pending_cleared);
        assert_eq!(state.device_pending_commands, 0);
        assert_eq!(
            outcome.records[0],
            WmoRendererFlushRecord {
                word0: 2u64 << 32,
                word8: 0x1111,
                word16: 0xffff_ffff | (2u64 << 32),
                word24: 0x400,
                word28: 0,
            }
        );
        assert_eq!(
            outcome.records[1],
            WmoRendererFlushRecord {
                word0: 2,
                word8: 0x1111,
                word16: 0,
                word24: 0,
                word28: 0,
            }
        );
        // field14 0x830 >> 4 = 0x83 = 131; context flag bit 0x20 is set
        // for 131, so selector 13 yields 0x10; selector 21 yields 1<<24.
        assert_eq!(
            outcome.records[2],
            WmoRendererFlushRecord {
                word0: 1u64 << 32,
                word8: 0x1111,
                word16: u64::from(0xabcdu32) | (0x10u64 << 32),
                word24: 0x0100_0000,
                word28: 0,
            }
        );
        assert_eq!(outcome.records[3].word0, 2);
        assert_eq!(outcome.records[3].word8, 0x1111);
        // field1c 0x140 >> 4 = 0x14 = 20; selector 11 -> 8, 19 -> 0x1000.
        assert_eq!(
            outcome.records[4],
            WmoRendererFlushRecord {
                word0: 0,
                word8: 0x2222,
                word16: 0x3333 | (8u64 << 32),
                word24: 0x1000,
                word28: 0,
            }
        );
        assert_eq!(outcome.records[5].word0, 1);
        assert_eq!(outcome.records[5].word8, 0x1111);
        assert_eq!(outcome.records[5].word16, 0x4444);
        assert_eq!(outcome.records[6].word16, 0x4444);
        // Duplicate resource tokens only queue once due bitset dedupe.
        assert_eq!(state.queue.items, vec![0x58, 0x60, 0x28, 0x158, 0x160]);
        assert_eq!(outcome.queue_items, state.queue.items);
        assert_eq!(
            outcome.barriers,
            vec![
                WmoRendererResourceBarrier::Transition {
                    flags: 2,
                    resource: 0x1111,
                    subresource: 0xffff_ffff,
                    state_before: 2,
                    state_after: 0x400,
                },
                WmoRendererResourceBarrier::Uav { resource: 0x1111 },
                WmoRendererResourceBarrier::Transition {
                    flags: 1,
                    resource: 0x1111,
                    subresource: 0xabcd,
                    state_before: 0x10,
                    state_after: 0x0100_0000,
                },
                WmoRendererResourceBarrier::Uav { resource: 0x1111 },
                WmoRendererResourceBarrier::Transition {
                    flags: 0,
                    resource: 0x2222,
                    subresource: 0x3333,
                    state_before: 8,
                    state_after: 0x1000,
                },
                WmoRendererResourceBarrier::Aliasing {
                    resource_before: 0x1111,
                    resource_after: 0x4444,
                },
                WmoRendererResourceBarrier::Aliasing {
                    resource_before: 0x1111,
                    resource_after: 0x4444,
                },
            ]
        );
    }

    #[test]
    fn d3d12_command_list_semantics_and_creation() {
        let material = WmoRendererMaterialResource {
            id: 0x1122_3344,
            object: WmoRendererMaterialObject {
                base: 0x1000,
                offset: 0x20,
                optional_resource: None,
            },
        };
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, []);
        let index = state.bind_material(Some(&material), 1).expect("index");
        assert_eq!(
            index.index_buffer_view(),
            WmoRendererIndexBufferView {
                buffer_location: 0x1020,
                size_in_bytes: 0x1122_3344,
                format: 57,
            }
        );
        let index32 = state.bind_material(Some(&material), 0).expect("index32");
        assert_eq!(index32.index_buffer_view().format, 42);
        let descriptors = [WmoRendererSubmitDescriptor {
            object: Some(WmoRendererSubmitObject {
                model_data_base: 0x5000,
                offset: 0x14,
                optional_resource: None,
            }),
            model_word: 0x20,
            reserved: 4,
            handle_state: 0x80,
        }];
        let submit = state.submit_models(2, &descriptors).expect("submit");
        assert_eq!(
            submit.vertex_buffer_views(),
            vec![WmoRendererVertexBufferView {
                buffer_location: 0x5018,
                size_in_bytes: 0x80,
                stride_in_bytes: 0x20,
            }]
        );
        let draw = WmoRendererBatchDrawCommand {
            slot: 0x68,
            batch_word: 300,
            arg_r8: 2,
            batch_dword: 12,
            stack_arg_5: 0xffff_fffe,
            stack_arg_6: 1,
            byte_arg_7: 0,
        };
        assert_eq!(
            draw.draw_indexed_instanced(),
            WmoRendererDrawIndexedInstanced {
                slot: 0x68,
                index_count_per_instance: 300,
                instance_count: 2,
                start_index_location: 12,
                base_vertex_location: -2,
                start_instance_location: 1,
            }
        );
        let create = pinned_renderer_command_list_create();
        assert_eq!(create.create_command_list_slot, 0x60);
        assert_eq!(create.close_slot, 0x48);
        assert_eq!(create.parent_device_offset, 0x88);
        assert_eq!(create.command_allocator_offset, 0x978);
        assert_eq!(create.wrapper_command_list_offset, 0x30);
        assert_eq!(create.node_mask, 0);
        assert_eq!(create.command_list_type, 0);
        assert!(create.initial_state_null);
    }

    #[test]
    fn draw_instanced_and_device_prepare_semantics() {
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, []);
        state.gate_object = Some(WmoRendererBatchGateObject {
            kind: 0,
            state: 1,
            payload: Some(1),
            table_index: 2,
        });
        state.batch_block_index = 3;
        let outcome = state.dispatch_draw_instanced_full(120, 2, 4, 1, 9);
        assert!(outcome.gate_passed);
        assert_eq!(
            outcome.draw_instanced,
            Some(WmoRendererDrawInstanced {
                slot: 0x60,
                vertex_count_per_instance: 120,
                instance_count: 2,
                start_vertex_location: 4,
                start_instance_location: 1,
            })
        );
        assert_eq!(outcome.quotient, 120);
        assert_eq!(outcome.delta, 120u32.wrapping_sub(1).wrapping_mul(2));
        assert_eq!(outcome.block_bits, 1 << 3);
        assert!(outcome.tls_guard_cleared);
        assert_eq!(outcome.draw_indexed_instanced, None);
        assert_eq!(outcome.command, None);

        let mut prepare = WmoRendererDevicePrepareState {
            active_mask: 0b0001,
            pending_mask: 0b0011,
            ring0_mask: 0b0011,
            ring1_mask: 0b0100,
            flags: 0,
            entries: vec![
                WmoRendererPrepareEntry {
                    descriptor_count: 0,
                    table_indexed: true,
                    ring_selector: 3,
                    source_base_index: 0,
                },
                WmoRendererPrepareEntry {
                    descriptor_count: 5,
                    table_indexed: false,
                    ring_selector: 3,
                    source_base_index: 0,
                },
                WmoRendererPrepareEntry {
                    descriptor_count: 2,
                    table_indexed: false,
                    ring_selector: 0,
                    source_base_index: 0,
                },
            ],
            counts: vec![
                WmoRendererPrepareCount { base: 10, count: 3 },
                WmoRendererPrepareCount::default(),
            ],
            rings: [
                WmoRendererDescriptorRing {
                    heap_handle: 0x100,
                    page_present: true,
                    page_capacity: 100,
                    page_used: 20,
                    page_alloc_unit: 64,
                    ..WmoRendererDescriptorRing::default()
                },
                WmoRendererDescriptorRing {
                    heap_handle: 0x200,
                    dirty: true,
                    page_present: false,
                    page_capacity: 0,
                    page_used: 0,
                    page_alloc_unit: 64,
                    ..WmoRendererDescriptorRing::default()
                },
            ],
        };
        let outcome = prepare.prepare();
        assert_eq!(outcome.active_mask_before, 0b0001);
        assert_eq!(outcome.active_mask_after, 0b0011);
        assert_eq!(outcome.pending_mask_after, 0);
        assert_eq!(outcome.flushed_indices, vec![0, 1]);
        // Ring 0: requested bit1=5 (mode1 capacity available -> skip),
        // ring1 skip? no, dirty -> active branch count1 -> mode0.
        // Ring1: requested bit2=2, dirty so no mode1; active request none;
        // count=max(1,0)=1 -> mode0 commit; dirty remains and triggers heaps.
        assert_eq!(
            outcome.ring_commits,
            vec![
                WmoRendererDescriptorCommit {
                    ring: 0,
                    count: 8,
                    mode: 1,
                    returned: true,
                },
                WmoRendererDescriptorCommit {
                    ring: 1,
                    count: 1,
                    mode: 0,
                    returned: true,
                },
            ]
        );
        assert_eq!(
            outcome.set_descriptor_heaps,
            Some(WmoRendererSetDescriptorHeaps {
                slot: 0xe0,
                count: 2,
                heaps: vec![0x200, 0x100],
            })
        );
        assert!(outcome.descriptor_heap_flag_set);
        assert!(outcome.descriptor_heap_flag_cleared);
        assert_eq!(outcome.flags_after, 0);
        // Ring1 page was full/dirty; mode0 reallocated rounded to 64 and dirty stays cleared after heaps.
        assert!(prepare.rings[1].page_present);
        assert_eq!(prepare.rings[1].page_capacity, 64);
        assert!(!prepare.rings[1].dirty);
        assert_eq!(prepare.pending_mask, 0);
        assert_eq!(outcome.flushes.len(), 2);
        assert_eq!(outcome.flushes[0].index, 0);
        assert_eq!(outcome.flushes[0].ring, 0);
        assert_eq!(outcome.flushes[0].count, 3);
        assert_eq!(outcome.flushes[0].source_start_index, 10);
        assert_eq!(outcome.flushes[0].copy_descriptors.slot, 0xb8);
        assert_eq!(outcome.flushes[0].copy_descriptors.dst_range_count, 1);
        assert_eq!(outcome.flushes[0].copy_descriptors.src_range_count, 3);
        assert_eq!(outcome.flushes[0].set_root_descriptor_table.slot, 0x100);
        assert_eq!(outcome.flushes[0].set_root_descriptor_table.root_index, 0);
        assert_eq!(outcome.flushes[1].index, 1);
        assert_eq!(outcome.flushes[1].count, 5);
        assert_eq!(outcome.flushes[1].source_start_index, 0);
        assert!(!outcome.flushes[0].skipped);
        assert!(!outcome.flushes[0].failed);
        assert_eq!(prepare.rings[0].page_used, 28);
    }

    #[test]
    fn device_prepare_active_branch_and_flush_copy_semantics() {
        let mut state = WmoRendererDevicePrepareState {
            active_mask: 0b0011,
            pending_mask: 0,
            ring0_mask: 0b0011,
            ring1_mask: 0,
            flags: 0,
            entries: vec![
                WmoRendererPrepareEntry {
                    descriptor_count: 4,
                    table_indexed: false,
                    ring_selector: 3,
                    source_base_index: 7,
                },
                WmoRendererPrepareEntry {
                    descriptor_count: 0,
                    table_indexed: true,
                    ring_selector: 3,
                    source_base_index: 100,
                },
            ],
            counts: vec![
                WmoRendererPrepareCount::default(),
                WmoRendererPrepareCount { base: 6, count: 2 },
            ],
            rings: [
                WmoRendererDescriptorRing {
                    dirty: true,
                    heap_handle: 0x10,
                    page_present: false,
                    page_alloc_unit: 16,
                    heap_type: 2,
                    descriptor_stride: 8,
                    page_cpu_base: 0x1000,
                    page_gpu_base: 0x2000,
                    ..WmoRendererDescriptorRing::default()
                },
                WmoRendererDescriptorRing::default(),
            ],
        };
        let outcome = state.prepare();
        // Active branch count = sum(4 + 2) + max(base 6) = 12; ring 1
        // still commits the clamped minimum of 1.
        assert_eq!(outcome.ring_commits.len(), 2);
        assert_eq!(outcome.ring_commits[0].ring, 0);
        assert_eq!(outcome.ring_commits[0].count, 12);
        assert!(outcome.ring_commits[0].returned);
        assert_eq!(outcome.ring_commits[1].ring, 1);
        assert_eq!(outcome.ring_commits[1].count, 1);
        assert_eq!(outcome.flushed_indices, vec![0, 1]);
        assert_eq!(outcome.flushes[0].count, 4);
        assert_eq!(outcome.flushes[0].source_start_index, 7);
        assert_eq!(outcome.flushes[0].copy_descriptors.dst_cpu_handle, 0x1000);
        assert_eq!(
            outcome.flushes[0].set_root_descriptor_table.gpu_handle,
            0x2000
        );
        assert_eq!(outcome.flushes[1].count, 4);
        assert_eq!(outcome.flushes[1].source_start_index, 104);
        assert_eq!(outcome.flushes[1].copy_descriptors.dst_cpu_handle, 0x1020);
        assert_eq!(
            outcome.flushes[1].set_root_descriptor_table.gpu_handle,
            0x2000
        );
        assert_eq!(outcome.flushes[1].copy_descriptors.heap_type, 2);
        assert_eq!(outcome.flushes[1].copy_descriptors.descriptor_stride, 8);
        assert_eq!(state.rings[0].page_used, 8);

        let mut skip_state = WmoRendererDevicePrepareState {
            flags: 0,
            entries: vec![WmoRendererPrepareEntry {
                descriptor_count: 0,
                table_indexed: true,
                ring_selector: 3,
                source_base_index: 0,
            }],
            counts: vec![WmoRendererPrepareCount::default()],
            ..WmoRendererDevicePrepareState::default()
        };
        let skipped = skip_state.flush_descriptor_index(0);
        assert!(skipped.skipped);
        assert!(!skipped.failed);
        assert_eq!(skipped.count, 0);

        let mut fail_state = WmoRendererDevicePrepareState {
            entries: vec![WmoRendererPrepareEntry {
                descriptor_count: 5,
                table_indexed: false,
                ring_selector: 0,
                source_base_index: 9,
            }],
            ..WmoRendererDevicePrepareState::default()
        };
        let failed = fail_state.flush_descriptor_index(0);
        assert!(failed.failed);
        assert!(!failed.skipped);
        assert_eq!(failed.ring, 1);
        assert_eq!(failed.count, 5);
        assert_eq!(failed.source_start_index, 9);
    }

    #[test]
    fn pair_bytes_and_execute_indirect_semantics() {
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, [(0x55, true)]);
        assert!(!state.set_pair_bytes(None).updated);
        let pair = state.set_pair_bytes(Some([0x12, 0x34]));
        assert!(pair.updated);
        assert_eq!(pair.bytes, [0x12, 0x34]);
        assert_eq!(state.pair_bytes, [0x12, 0x34]);

        state.gate_object = Some(WmoRendererBatchGateObject {
            kind: 0,
            state: 1,
            payload: Some(1),
            table_index: 1,
        });
        state.batch_block_index = 2;
        state.device_pending_commands = 1;
        let outcome = state.dispatch_execute_indirect_full(
            WMO_RENDERER_INDIRECT_SIGNATURE_PRIMARY_OFFSET,
            0x9000,
            17,
            0x2000,
            0x30,
            0,
            0x4000,
            Some(0x55),
            7,
        );
        assert!(outcome.gate_passed);
        assert_eq!(outcome.block_bits, 1 << 2);
        assert!(outcome.flush_called);
        assert!(outcome.prepare_called);
        assert_eq!(outcome.flush_calls, 1);
        assert_eq!(outcome.prepare_calls, 1);
        assert!(outcome.tls_guard_cleared);
        assert_eq!(
            outcome.state_update,
            Some(WmoRendererStateUpdate {
                query_word: 0x404,
                desired_state: 4,
                key: 0x4000,
                entry_created: true,
                previous_state: 0,
                update_emitted: false,
                record_byte10: 0,
                record_dword14: 0,
            })
        );
        let execute = outcome.execute.expect("execute indirect");
        assert_eq!(execute.slot, 0x1d8);
        assert_eq!(execute.signature_offset, 0xe70);
        assert_eq!(execute.command_signature, 0x9000);
        assert_eq!(execute.max_command_count, 17);
        assert_eq!(execute.argument_buffer, 0x2000);
        assert_eq!(execute.argument_buffer_offset, 0x30);
        assert_eq!(execute.count_buffer, 0);
        assert_eq!(execute.count_buffer_offset, 0);
        assert_eq!(execute.cleanup_token, Some(0x55));
        assert!(execute.cleanup_queued);
        assert_eq!(state.queue.items, vec![0x55]);
        assert_eq!(state.render_state.get(&0x4000).unwrap().state, 4);

        // Existing entry with a different state emits the transition record.
        state.render_state.insert(
            0x4001,
            WmoRendererStateEntry {
                key: 0x4001,
                word: 0x404,
                state: 2,
            },
        );
        state.queue.items.clear();
        let outcome = state.dispatch_execute_indirect_full(
            WMO_RENDERER_INDIRECT_SIGNATURE_SECONDARY_OFFSET,
            0x9001,
            5,
            0x2100,
            0x40,
            0,
            0x4001,
            None,
            8,
        );
        assert_eq!(outcome.execute.unwrap().signature_offset, 0xe78);
        let update = outcome.state_update.unwrap();
        assert!(!update.entry_created);
        assert!(update.update_emitted);
        assert_eq!(update.previous_state, 2);
        assert_eq!(update.desired_state, 4);
        assert_eq!(update.record_dword14, 0xffff_ffff);
        assert_eq!(state.render_state.get(&0x4001).unwrap().state, 4);

        // State byte already 4 or object state non-zero skips registration.
        let outcome =
            state.dispatch_execute_indirect_full(0xe78, 0x9002, 1, 0x2200, 0, 0, 0x4001, None, 9);
        assert_eq!(outcome.state_update, None);
        let outcome =
            state.dispatch_execute_indirect_full(0xe78, 0x9003, 1, 0x2300, 0, 1, 0x4002, None, 9);
        assert_eq!(outcome.state_update, None);
        assert!(!state.render_state.contains_key(&0x4002));

        // Gate failure returns without state or command emission.
        state.gate_object.as_mut().unwrap().state = 2;
        let outcome =
            state.dispatch_execute_indirect_full(0xe70, 0x9004, 1, 0x2400, 0, 0, 0x4003, None, 9);
        assert!(!outcome.gate_passed);
        assert_eq!(outcome.execute, None);
        assert!(!state.render_state.contains_key(&0x4003));
    }

    #[test]
    fn direct_index_bind_and_shading_rate_semantics() {
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, [(0x77, true)]);
        state.batch_block_index = 1;
        let object = WmoRendererMaterialObject {
            base: 0x1000,
            offset: 0x20,
            optional_resource: Some(0x77),
        };
        let outcome = state.dispatch_index_bind_full(Some(&object), 0x20, 9, 0, 0x5000, 0);
        assert!(outcome.applied);
        assert_eq!(outcome.block_bit, 1 << 1);
        assert_eq!(
            outcome.state_update,
            Some(WmoRendererStateUpdate {
                query_word: 0x101,
                desired_state: 1,
                key: 0x5000,
                entry_created: true,
                previous_state: 0,
                update_emitted: false,
                record_byte10: 0,
                record_dword14: 0,
            })
        );
        let command = outcome.command.expect("direct index command");
        assert_eq!(command.slot, 0x158);
        assert_eq!(command.address, 0x1020);
        assert_eq!(command.material_id, 9);
        assert_eq!(command.sub_index, 1);
        assert_eq!(command.command_code, 0x39);
        let view = outcome.index_buffer_view().unwrap();
        assert_eq!(view.buffer_location, 0x1020);
        assert_eq!(view.size_in_bytes, 9);
        assert_eq!(view.format, 0x39);
        assert!(outcome.optional_resource_queued);
        assert_eq!(state.queue.items, vec![0x77]);

        state.queue.items.clear();
        let outcome = state.dispatch_index_bind_full(Some(&object), 0x30, 10, 1, 0x5000, 0);
        assert_eq!(outcome.state_update, None);
        let command = outcome.command.unwrap();
        assert_eq!(command.address, 0x1030);
        assert_eq!(command.sub_index, 0);
        assert_eq!(command.command_code, 0x2a);
        // Resource already queued for this queue id.
        assert!(!outcome.optional_resource_queued);

        state.render_state.insert(
            0x5001,
            WmoRendererStateEntry {
                key: 0x5001,
                word: 0x101,
                state: 2,
            },
        );
        let outcome = state.dispatch_index_bind_full(Some(&object), 0, 1, 0, 0x5001, 0);
        let update = outcome.state_update.unwrap();
        assert!(!update.entry_created);
        assert!(update.update_emitted);
        assert_eq!(update.previous_state, 2);
        assert_eq!(update.desired_state, 1);
        assert_eq!(update.query_word, 0x101);
        assert_eq!(update.record_dword14, 0xffff_ffff);
        let outcome = state.dispatch_index_bind_full(Some(&object), 0, 1, 0, 0x5002, 1);
        assert_eq!(outcome.state_update, None);
        assert!(!state.render_state.contains_key(&0x5002));
        let mut disabled = WmoRendererDispatchState::new(false, true, 0, 0, []);
        assert!(
            !disabled
                .dispatch_index_bind_full(Some(&object), 0, 1, 0, 0x5003, 0)
                .applied
        );
        assert!(
            !state
                .dispatch_index_bind_full(None, 0, 1, 0, 0x5004, 0)
                .applied
        );

        state.batch_block_index = 2;
        let entries = vec![
            WmoRendererShadingRateEntry {
                resolved_resource: 0xa000,
                resource_pointer: 0x8000,
                value: 5,
                key_low: 0x11,
                key_high: 0x22,
                state: 0,
            },
            WmoRendererShadingRateEntry {
                resolved_resource: 0,
                resource_pointer: 0x8100,
                value: 7,
                key_low: 0,
                key_high: 0,
                state: 0,
            },
            WmoRendererShadingRateEntry {
                resolved_resource: 0,
                resource_pointer: 0x8200,
                value: 9,
                key_low: 0,
                key_high: 0,
                state: 1,
            },
        ];
        state.shading_entries.insert(
            1,
            WmoRendererStateEntry {
                key: 1,
                word: 0x1515,
                state: 3,
            },
        );
        let outcome = state.dispatch_shading_rate_image_full(true, &entries);
        assert!(outcome.applied);
        assert!(outcome.frame_flag);
        assert_eq!(outcome.block_bit, 1 << 2);
        let combined = (0x22u64 << 32) | 0x11;
        assert_eq!(
            outcome.resource_update,
            Some(WmoRendererShadingResourceUpdate {
                key: combined,
                entry_created: true,
                update_emitted: false,
                previous_resource: 0,
                new_resource: 0x8000,
                record: None,
            })
        );
        assert_eq!(outcome.entry_updates.len(), 2);
        assert!(outcome.entry_updates[0].entry_created);
        assert!(!outcome.entry_updates[0].update_emitted);
        assert_eq!(outcome.entry_updates[0].new_state, 0x15);
        assert!(outcome.entry_updates[1].update_emitted);
        assert_eq!(outcome.entry_updates[1].previous_state, 3);
        assert_eq!(
            outcome.entry_updates[1].record,
            Some(WmoRendererStateRecord {
                key: 0x8100,
                qword8: 0,
                byte10: 4,
                byte11: 3,
                byte12: 0x15,
                dword14: 7,
            })
        );
        assert_eq!(
            outcome.command,
            Some(WmoRendererShadingRateImage {
                slot: 0x270,
                resource: 0xa000,
            })
        );

        let outcome = state.dispatch_shading_rate_image_full(true, &entries);
        let resource_update = outcome.resource_update.unwrap();
        assert!(!resource_update.entry_created);
        assert!(!resource_update.update_emitted);
        assert_eq!(resource_update.record, None);
        assert!(
            outcome
                .entry_updates
                .iter()
                .all(|update| !update.entry_created && !update.update_emitted)
        );

        let mut updated_entries = entries.clone();
        updated_entries[0].resource_pointer = 0x8010;
        let outcome = state.dispatch_shading_rate_image_full(true, &updated_entries);
        let resource_update = outcome.resource_update.unwrap();
        assert!(resource_update.update_emitted);
        assert_eq!(resource_update.previous_resource, 0x8000);
        assert_eq!(resource_update.new_resource, 0x8010);
        assert_eq!(
            resource_update.record,
            Some(WmoRendererStateRecord {
                key: 0x8000,
                qword8: 0x8010,
                byte10: 0x0c,
                byte11: 0x80,
                byte12: 0x80,
                dword14: 0xffff_ffff,
            })
        );

        let outcome = state.dispatch_shading_rate_image_full(true, &[]);
        assert!(outcome.resource_update.is_none());
        assert_eq!(
            outcome.command,
            Some(WmoRendererShadingRateImage {
                slot: 0x270,
                resource: 0,
            })
        );
        let outcome = state.dispatch_shading_rate_image_full(false, &entries);
        assert!(!outcome.frame_flag);
        assert_eq!(outcome.block_bit, 0);
        assert_eq!(
            outcome.command,
            Some(WmoRendererShadingRateImage {
                slot: 0x270,
                resource: 0,
            })
        );
        let mut disabled = WmoRendererDispatchState::new(false, true, 0, 0, []);
        let outcome = disabled.dispatch_shading_rate_image_full(true, &entries);
        assert!(!outcome.applied);
        assert_eq!(outcome.command, None);
    }

    #[test]
    fn default_outputs_and_model_array_submit_semantics() {
        let outputs = pinned_renderer_default_outputs();
        assert_eq!(
            outputs,
            WmoRendererDefaultOutputs {
                output0: 0,
                output1: 0x3f80_0000,
                output2: 0,
                output3: 0x3f80_0000,
                output4: 0,
                output5: 0x3f80_0000,
            }
        );

        let mut state =
            WmoRendererDispatchState::new(true, true, 0, 0, [(0x11, true), (0x22, true)]);
        state.batch_block_index = 3;
        state.render_state.insert(
            0x7001,
            WmoRendererStateEntry {
                key: 0x7001,
                word: 0x202,
                state: 5,
            },
        );
        let entries = vec![
            WmoRendererModelArrayEntry {
                present: true,
                object_state_byte: 0,
                state_key: 0x7000,
                buffer_base: 0x1000,
                buffer_offset: 0x20,
                size_in_bytes: 16,
                stride_in_bytes: 32,
                optional_resource: Some(0x11),
            },
            WmoRendererModelArrayEntry {
                present: true,
                object_state_byte: 0,
                state_key: 0x7001,
                buffer_base: 0x2000,
                buffer_offset: 0,
                size_in_bytes: 24,
                stride_in_bytes: 48,
                optional_resource: None,
            },
            WmoRendererModelArrayEntry {
                present: true,
                object_state_byte: 1,
                state_key: 0x7002,
                buffer_base: 0x3000,
                buffer_offset: 4,
                size_in_bytes: 8,
                stride_in_bytes: 12,
                optional_resource: Some(0x22),
            },
            WmoRendererModelArrayEntry {
                present: false,
                object_state_byte: 0,
                state_key: 0x7003,
                buffer_base: 0x4000,
                buffer_offset: 0,
                size_in_bytes: 4,
                stride_in_bytes: 4,
                optional_resource: None,
            },
        ];
        let outcome = state.dispatch_model_array_submit_full(1, &entries);
        assert!(outcome.applied);
        assert_eq!(outcome.start_slot, 1);
        assert_eq!(outcome.processed_count, 3);
        assert_eq!(outcome.block_bit, 1 << 3);
        assert_eq!(outcome.block_bits, 1 << 3);
        assert_eq!(outcome.command_slot, 0x160);
        assert_eq!(outcome.state_updates.len(), 2);
        assert_eq!(
            outcome.state_updates[0],
            WmoRendererStateUpdate {
                query_word: 0x202,
                desired_state: 2,
                key: 0x7000,
                entry_created: true,
                previous_state: 0,
                update_emitted: false,
                record_byte10: 0,
                record_dword14: 0,
            }
        );
        assert_eq!(
            outcome.state_updates[1],
            WmoRendererStateUpdate {
                query_word: 0x202,
                desired_state: 2,
                key: 0x7001,
                entry_created: false,
                previous_state: 5,
                update_emitted: true,
                record_byte10: 0,
                record_dword14: 0xffff_ffff,
            }
        );
        assert_eq!(
            outcome.records,
            vec![
                WmoRendererVertexBufferView {
                    buffer_location: 0x1020,
                    size_in_bytes: 16,
                    stride_in_bytes: 32,
                },
                WmoRendererVertexBufferView {
                    buffer_location: 0x2000,
                    size_in_bytes: 24,
                    stride_in_bytes: 48,
                },
                WmoRendererVertexBufferView {
                    buffer_location: 0x3004,
                    size_in_bytes: 8,
                    stride_in_bytes: 12,
                },
            ]
        );
        assert_eq!(outcome.queued_resources, vec![0x11, 0x22]);
        assert_eq!(state.queue.items, vec![0x11, 0x22]);
        assert!(!state.render_state.contains_key(&0x7002));

        let outcome = state.dispatch_model_array_submit_full(1, &entries[..2]);
        assert!(outcome.state_updates.is_empty());
        assert_eq!(outcome.queued_resources, Vec::<u64>::new());
        assert_eq!(outcome.processed_count, 2);

        let outcome = state.dispatch_model_array_submit_full(2, &[]);
        assert!(outcome.applied);
        assert_eq!(outcome.processed_count, 0);
        assert_eq!(outcome.block_bit, 0);
        assert!(outcome.records.is_empty());
        let mut disabled = WmoRendererDispatchState::new(false, true, 0, 0, []);
        let outcome = disabled.dispatch_model_array_submit_full(0, &entries);
        assert!(!outcome.applied);
        assert!(outcome.records.is_empty());
    }

    #[test]
    fn device_state_slots_and_d3d12_command_list_interface_map() {
        let state = WmoRendererDispatchState::new(false, true, 0, 0, []);
        let outcome = state.record_device_state_slots(0x1122_3344, 0x5566_7788);
        assert_eq!(outcome.slot_8003, 0x140);
        assert_eq!(outcome.slot_8007, 0x148);
        assert_eq!(
            outcome.record_8003,
            Some(WmoRendererStateRecord {
                key: 0x1122_3344,
                qword8: 0,
                byte10: 0x03,
                byte11: 0x80,
                byte12: 0x80,
                dword14: 0xffff_ffff,
            })
        );
        assert_eq!(
            outcome.record_8007,
            Some(WmoRendererStateRecord {
                key: 0x5566_7788,
                qword8: 0,
                byte10: 0x07,
                byte11: 0x80,
                byte12: 0x80,
                dword14: 0xffff_ffff,
            })
        );
        let disabled = WmoRendererDispatchState::new(true, false, 0, 0, []);
        assert_eq!(disabled.record_device_state_8003(1), None);
        assert_eq!(disabled.record_device_state_8007(2), None);
        assert_eq!(
            WMO_RENDERER_D3D12_INTERFACE_OFFSETS,
            [0x68, 0x70, 0x78, 0x80, 0x88, 0x90]
        );
        assert_eq!(
            WMO_RENDERER_D3D12_INTERFACES
                .iter()
                .map(|interface| interface.name)
                .collect::<Vec<_>>(),
            vec![
                "ID3D12GraphicsCommandList1",
                "ID3D12GraphicsCommandList2",
                "ID3D12GraphicsCommandList3",
                "ID3D12GraphicsCommandList4",
                "ID3D12GraphicsCommandList5",
                "ID3D12GraphicsCommandList6",
            ]
        );
        assert_eq!(
            WMO_RENDERER_D3D12_INTERFACES[4].iid,
            [
                0x59, 0x08, 0x05, 0x55, 0x24, 0x40, 0x4c, 0x47, 0x87, 0xf5, 0x64, 0x72, 0xea, 0xee,
                0x44, 0xea,
            ]
        );
        assert_eq!(WMO_RENDERER_D3D12_INTERFACES[5].last_vtable_slot, 0x278);
    }

    #[test]
    fn resource_handle_registration_packs_desc_and_maps_shared_handle() {
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, []);
        let desc = WmoRendererResourceDesc {
            dimension: 3,
            width: 1024,
            height: 512,
            depth_or_array_size: 5,
            mip_levels: 11,
            format: 28,
            sample_count: 4,
            flags: 1,
        };
        let packed = pinned_renderer_resource_pack_desc(&desc).expect("packed");
        assert_eq!(packed.width_m1, 1023);
        assert_eq!(packed.height_m1, 511);
        assert_eq!(packed.format_code, 0x1f);
        assert_eq!(packed.flags_mask, 0x1d);
        assert_eq!(
            packed.packed,
            0x0000_0002 | (0x1f << 4) | (4 << 12) | (10 << 23) | (2 << 27)
        );
        assert_eq!(pinned_renderer_resource_dimension_tag(1), None);
        assert_eq!(pinned_renderer_resource_dimension_tag(2), Some(0));
        assert_eq!(pinned_renderer_resource_dimension_tag(3), Some(2));
        assert_eq!(pinned_renderer_resource_dimension_tag(4), Some(8));
        assert_eq!(pinned_renderer_resource_format_code(0x73), 0x12);
        assert_eq!(pinned_renderer_resource_format_code(0x74), 0);
        assert_eq!(pinned_renderer_resource_sample_count_log2(1), 0);
        assert_eq!(pinned_renderer_resource_sample_count_log2(16), 4);
        assert_eq!(pinned_renderer_resource_flags_mask(8), 0x18);
        assert_eq!(pinned_renderer_resource_flags_mask(4), 0x1b);

        let opened = state.open_shared_resource(0xabc, Ok(0x9001), Some(desc), 0x20000, 0, None);
        assert_eq!(opened.result_code, 0);
        assert_eq!(opened.hresult, 0);
        assert_eq!(opened.handle, Some(0x1000));
        assert!(opened.release_opened_called);
        assert_eq!(opened.open_handle_slot, 0x100);
        let entry = opened.entry.expect("entry");
        assert_eq!(entry.com_resource, 0x9001);
        assert_eq!(entry.allocation_size, 0x20000);
        assert_eq!(state.resource_list0, vec![0x1000]);
        assert_eq!(state.resource_total_bytes, 0x20000);

        let existing = state.register_existing_resource(0x9002, desc, 0x1000, 1);
        assert_eq!(
            existing.function,
            WMO_RENDERER_RESOURCE_REGISTER_EXISTING_FN
        );
        assert_eq!(existing.handle, Some(0x1001));
        assert_eq!(state.resource_list1, vec![0x1001]);
        assert_eq!(state.resource_total_bytes, 0x21000);

        let failure = state.open_shared_resource(
            0xabc,
            Err(WMO_RENDERER_HRESULT_DEVICE_REMOVED),
            Some(desc),
            0,
            0,
            Some(WMO_RENDERER_HRESULT_DEVICE_HUNG),
        );
        assert_eq!(failure.result_code, 0x403);
        assert_eq!(failure.hresult, WMO_RENDERER_HRESULT_DEVICE_HUNG);
        assert!(failure.device_removed_reason_queried);
        assert_eq!(failure.handle, None);
        assert!(!failure.release_opened_called);

        let oom = pinned_renderer_open_shared_error_code(WMO_RENDERER_HRESULT_OUT_OF_MEMORY, None);
        assert_eq!(oom, (0x402, WMO_RENDERER_HRESULT_OUT_OF_MEMORY, false));
        let failed = pinned_renderer_open_shared_error_code(WMO_RENDERER_HRESULT_FAIL, Some(0));
        assert_eq!(failed, (0x401, WMO_RENDERER_HRESULT_FAIL, true));
        let ok = pinned_renderer_open_shared_error_code(0, None);
        assert_eq!(ok, (0x400, 0, false));
        let unsupported = state.register_resource(
            0x9003,
            WmoRendererResourceDesc {
                dimension: 1,
                ..desc
            },
            0,
            0,
        );
        assert!(!unsupported.registered);
        assert_eq!(
            unsupported.failure,
            Some(WmoRendererResourceFailure::UnsupportedDimension(1))
        );
    }

    #[test]
    fn placed_resource_converts_descriptor_and_forwards_clear_value() {
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, []);
        let mut extra = [0u8; 9];
        extra[0] = 0x41;
        extra[1] = 0x03;
        extra[8] = 0x5a;
        let mut clear_data = [0u8; 16];
        clear_data[..4].copy_from_slice(&1.0f32.to_le_bytes());
        clear_data[4] = 0x77;
        let desc = WmoRendererGameResourceDesc {
            dimension_code: 6,
            byte_1: 0,
            flags: 0x47,
            format_code: 28,
            extra,
            width: 1024,
            height: 512,
            depth: 7,
            array_size: 3,
            mip_levels: 5,
            sample_log2: 2,
            clear_data,
            byte_3c: 1,
            byte_3d: 1,
            byte_3e: 1,
            layout_selector: 0,
        };
        assert_eq!(pinned_renderer_placed_dimension(0), Some(2));
        assert_eq!(pinned_renderer_placed_dimension(7), Some(3));
        assert_eq!(pinned_renderer_placed_dimension(8), Some(4));
        assert_eq!(pinned_renderer_placed_dimension(9), None);
        assert!(pinned_renderer_format_has_depth_stencil(0x87));
        assert!(!pinned_renderer_format_has_depth_stencil(28));
        assert_eq!(pinned_renderer_placed_layout(0, 0), Some(0));
        assert_eq!(pinned_renderer_placed_layout(1, 0), Some(2));
        assert_eq!(pinned_renderer_placed_format_default(28), Some(0x24));
        assert_eq!(pinned_renderer_placed_format_selected(28), Some(0x21));
        let packed = pinned_renderer_placed_pack(&desc);
        assert_eq!(packed.width_m1, 1023);
        assert_eq!(packed.height_m1, 511);
        assert_eq!(packed.format_code, 28);
        assert_eq!(packed.flags_mask, 0xc7);
        let conversion = pinned_renderer_placed_convert(&desc).expect("conversion");
        assert_eq!(conversion.desc.dimension, 3);
        assert_eq!(conversion.desc.width, 1024);
        assert_eq!(conversion.desc.height, 512);
        assert_eq!(conversion.desc.depth_or_array_size, 18);
        assert_eq!(conversion.desc.mip_levels, 5);
        assert_eq!(conversion.desc.format, 0x21);
        assert_eq!(conversion.desc.sample_count, 4);
        assert_eq!(conversion.desc.sample_quality, 0);
        assert_eq!(conversion.desc.flags, 0x25);
        assert_eq!(conversion.extra_byte, 0x5a);

        let outcome =
            state.create_placed_resource(desc, 4, 0x7001, 0x9000, 0x8000, Ok(0x9101), None);
        assert!(outcome.created);
        assert!(!outcome.cleanup_called);
        assert_eq!(outcome.result_code, 0);
        assert_eq!(outcome.handle, Some(0x1000));
        assert_eq!(outcome.initial_state, 0xa0);
        assert_eq!(outcome.heap_pointer, 0x8018);
        assert_eq!(outcome.entry.expect("entry").heap_pointer, 0x8018);
        let clear = outcome.clear_value.expect("clear");
        assert_eq!(clear.format, 0x24);
        assert_eq!(clear.kind, WmoRendererClearValueKind::Color);
        assert_eq!(clear.data, clear_data);
        assert!(state.resource_list0.is_empty());
        assert_eq!(state.resource_total_bytes, 0);

        let failed = state.create_placed_resource(
            desc,
            4,
            0x7001,
            0x9000,
            0x8000,
            Err(WMO_RENDERER_HRESULT_DEVICE_HUNG),
            Some(WMO_RENDERER_HRESULT_DEVICE_RESET),
        );
        assert!(!failed.created);
        assert!(failed.cleanup_called);
        assert_eq!(failed.result_code, 0x403);
        assert_eq!(failed.hresult, WMO_RENDERER_HRESULT_DEVICE_HUNG);
        assert!(!failed.device_removed_reason_queried);
        assert_eq!(failed.handle, None);
    }

    #[test]
    fn companion_resource_creates_committed_and_reserved_with_registry_insert() {
        let mut state = WmoRendererDispatchState::new(true, true, 0, 0, []);
        state.manager_c0_nonzero = true;
        state.view_object_present = true;
        let mut extra = [0u8; 9];
        extra[1] = 0x04;
        let clear_data = [0x11u8; 16];
        let desc = WmoRendererGameResourceDesc {
            dimension_code: 8,
            byte_1: 2,
            flags: 0x40,
            format_code: 0x84,
            extra,
            width: 256,
            height: 128,
            depth: 4,
            array_size: 1,
            mip_levels: 6,
            sample_log2: 1,
            clear_data,
            byte_3c: 0,
            byte_3d: 0,
            byte_3e: 0,
            layout_selector: 0,
        };
        assert_eq!(pinned_renderer_companion_view_value(0), Some(0x2800_0000));
        assert_eq!(pinned_renderer_companion_view_value(5), Some(0));
        assert_eq!(pinned_renderer_companion_view_value(6), Some(1));
        assert_eq!(pinned_renderer_companion_view_value(9), None);
        assert_eq!(
            pinned_renderer_companion_heap_flags(0x40, false),
            WMO_RENDERER_D3D12_HEAP_FLAG_SHARED
        );
        assert_eq!(
            pinned_renderer_companion_heap_flags(0x40, true),
            WMO_RENDERER_D3D12_HEAP_FLAG_SHARED | WMO_RENDERER_D3D12_HEAP_FLAG_CREATE_NOT_ZEROED
        );

        let outcome = state.create_companion_resource(desc, 5, 0x4000, Ok(0x9301), None);
        assert_eq!(
            outcome.creation_path,
            WmoRendererResourceCreationPath::Committed
        );
        assert_eq!(outcome.creation_slot, 0xd8);
        assert_eq!(outcome.heap_flags, 0x1001);
        assert_eq!(
            outcome.heap_properties,
            Some(WmoRendererHeapProperties {
                heap_type: 1,
                cpu_page_property: 0,
                memory_pool_preference: 0,
                creation_node_mask: 1,
                visible_node_mask: 1,
            })
        );
        assert!(outcome.created);
        assert_eq!(outcome.handle, Some(0x1000));
        assert!(outcome.view_registration_called);
        assert_eq!(outcome.view_index, 2);
        assert_eq!(outcome.view_table_value, 0x7800_0000);
        assert_eq!(outcome.initial_state, 0x40);
        assert_eq!(outcome.entry.expect("entry").heap_pointer, 0x1020);
        assert_eq!(state.resource_list0, vec![0x1000]);
        assert_eq!(state.resource_total_bytes, 0x4000);

        let reserved = state.create_companion_resource(
            WmoRendererGameResourceDesc {
                layout_selector: 1,
                byte_1: 5,
                ..desc
            },
            16,
            0x2000,
            Ok(0x9302),
            None,
        );
        assert_eq!(
            reserved.creation_path,
            WmoRendererResourceCreationPath::Reserved
        );
        assert_eq!(reserved.creation_slot, 0xf0);
        assert_eq!(reserved.heap_properties, None);
        assert_eq!(reserved.heap_flags, 0);
        assert!(!reserved.view_registration_called);
        assert_eq!(reserved.handle, Some(0x1001));
        assert_eq!(state.resource_list0, vec![0x1001, 0x1000]);
        assert_eq!(state.resource_total_bytes, 0x6000);

        let failed = state.create_companion_resource(
            desc,
            5,
            0,
            Err(WMO_RENDERER_HRESULT_OUT_OF_MEMORY),
            None,
        );
        assert!(!failed.created);
        assert!(failed.cleanup_called);
        assert_eq!(failed.result_code, 0x402);
        assert_eq!(failed.hresult, WMO_RENDERER_HRESULT_OUT_OF_MEMORY);
        assert_eq!(failed.handle, None);
    }

    #[test]
    fn fence_sync_and_descriptor_flush_retry() {
        let mut fence = WmoRendererFenceSyncState {
            status_hresult: 0,
            status_payload: 0,
            sequence: 5,
            callback_pending: true,
        };
        let sync = fence.sync(WmoRendererFenceSyncInput {
            completed_value: 3,
            signal_hresult: 0,
            fence_hresult: 0,
            device_removed_reason: None,
            event_handle: 0xe1,
        });
        assert!(sync.success);
        assert_eq!(sync.sequence_before, 5);
        assert_eq!(sync.sequence_after, 6);
        assert_eq!(sync.callback_sequence, Some(6));
        assert_eq!(sync.signal_slot, 0x70);
        assert_eq!(sync.signal_value, 6);
        assert_eq!(sync.fence_slot, 0x48);
        assert!(sync.set_event_called);
        assert!(sync.event_wait_called);
        assert_eq!(sync.event_handle, 0xe1);
        assert_eq!(sync.wait_timeout, 0xffff_ffff);
        assert_eq!(sync.pool_release_completed_value, 3);
        assert_eq!(sync.pool_release_sequence_value, 6);

        let mut failed_fence = WmoRendererFenceSyncState {
            status_hresult: 0,
            status_payload: 0,
            sequence: 0,
            callback_pending: false,
        };
        let signal_fail = failed_fence.sync(WmoRendererFenceSyncInput {
            completed_value: 0,
            signal_hresult: WMO_RENDERER_HRESULT_FAIL,
            fence_hresult: 0,
            device_removed_reason: Some(WMO_RENDERER_HRESULT_DEVICE_HUNG),
            event_handle: 0,
        });
        assert!(!signal_fail.success);
        assert_eq!(signal_fail.result_code, 0x403);
        assert_eq!(signal_fail.hresult, WMO_RENDERER_HRESULT_DEVICE_HUNG);
        assert!(signal_fail.device_removed_reason_queried);
        assert!(!signal_fail.set_event_called);
        assert!(!signal_fail.event_wait_called);

        let mut precheck_fence = WmoRendererFenceSyncState {
            status_hresult: WMO_RENDERER_HRESULT_OUT_OF_MEMORY,
            status_payload: 9,
            sequence: 11,
            callback_pending: true,
        };
        let precheck_fail = precheck_fence.sync(WmoRendererFenceSyncInput::default());
        assert!(!precheck_fail.success);
        assert_eq!(precheck_fail.precheck_result_code, 0x402);
        assert_eq!(precheck_fail.sequence_after, 11);
        assert!(!precheck_fail.signal_called);

        let mut prepare = WmoRendererDevicePrepareState {
            entries: vec![WmoRendererPrepareEntry {
                descriptor_count: 2,
                source_base_index: 1,
                ring_selector: 3,
                table_indexed: false,
            }],
            rings: [WmoRendererDescriptorRing::default(); 2],
            ..WmoRendererDevicePrepareState::default()
        };
        let mut retry_fence = WmoRendererFenceSyncState {
            status_hresult: 0,
            status_payload: 0,
            sequence: 20,
            callback_pending: false,
        };
        let retry = prepare.flush_descriptor_index_with_fence(
            0,
            &mut retry_fence,
            WmoRendererFenceSyncInput {
                completed_value: 7,
                signal_hresult: 0,
                fence_hresult: 0,
                device_removed_reason: None,
                event_handle: 0x55,
            },
            &[0xaa, 0xbb, 0xcc],
            WmoRendererReclaimedDescriptorPage {
                present: true,
                capacity: 4,
                page_offset: 0,
                page_cpu_base: 0x1000,
                page_gpu_base: 0x2000,
                heap_type: 1,
                descriptor_stride: 0x20,
            },
        );
        assert!(retry.first_failed);
        assert!(retry.fence_sync.expect("sync").success);
        assert!(retry.reclaimed_page_applied);
        assert!(!retry.retry_failed);
        assert!(!retry.fatal_called);
        assert_eq!(retry.final_flush.count, 2);
        assert_eq!(retry.final_flush.source_start_index, 1);
        assert_eq!(retry.final_flush.copy_descriptors.dst_cpu_handle, 0x1000);
        assert_eq!(retry.final_flush.copy_descriptors.slot, 0xb8);
        assert_eq!(retry.final_flush.set_root_descriptor_table.slot, 0x100);
        assert_eq!(retry.source_handle, Some(0xbb));
    }

    #[test]
    fn descriptor_flush_copies_exact_opaque_descriptor_bytes() {
        let mut table = WmoRendererDescriptorByteTable {
            descriptor_stride: 32,
            source_handles: vec![0x1000, 0x2000, 0x3000, 0x4000],
            source_descriptors: (0..4u8)
                .map(|index| {
                    (0..32u8)
                        .map(|byte| index.wrapping_mul(17).wrapping_add(byte))
                        .collect()
                })
                .collect(),
            destination_bytes: vec![0u8; 128],
        };
        let flush = WmoRendererDescriptorFlush {
            index: 2,
            ring: 0,
            count: 2,
            source_start_index: 1,
            copy_descriptors: WmoRendererCopyDescriptors {
                slot: WMO_RENDERER_D3D12_COPY_DESCRIPTORS_SLOT,
                dst_range_count: 1,
                dst_cpu_handle: 0x5000,
                dst_range_size: 2,
                src_range_count: 2,
                source_start_index: 1,
                heap_type: 1,
                descriptor_stride: 32,
            },
            set_root_descriptor_table: WmoRendererSetGraphicsRootDescriptorTable {
                slot: WMO_RENDERER_D3D12_SET_ROOT_DESCRIPTOR_TABLE_SLOT,
                root_index: 2,
                gpu_handle: 0x6000,
            },
            skipped: false,
            failed: false,
        };
        let outcome = table.copy_flush_bytes(&flush, 64).expect("copy");
        assert_eq!(outcome.source_start_index, 1);
        assert_eq!(outcome.count, 2);
        assert_eq!(outcome.descriptor_stride, 32);
        assert_eq!(outcome.source_byte_offset, 32);
        assert_eq!(outcome.destination_byte_offset, 64);
        assert_eq!(outcome.byte_count, 64);
        assert_eq!(outcome.source_handle, 0x2000);
        assert_eq!(outcome.destination_handle, 0x5000);
        assert_eq!(outcome.root_gpu_handle, 0x6000);
        let mut expected = Vec::new();
        expected.extend_from_slice(&table.source_descriptors[1]);
        expected.extend_from_slice(&table.source_descriptors[2]);
        assert_eq!(outcome.copied_bytes, expected);
        assert_eq!(&table.destination_bytes[64..128], expected.as_slice());
        let mut short = WmoRendererDescriptorByteTable {
            descriptor_stride: 16,
            source_handles: vec![1],
            source_descriptors: vec![vec![9; 15]],
            destination_bytes: vec![0; 32],
        };
        let mut short_flush = flush;
        short_flush.source_start_index = 0;
        short_flush.count = 1;
        assert_eq!(
            short.copy_flush_bytes(&short_flush, 0),
            Err(WmoRendererDescriptorCopyError::DescriptorLengthMismatch)
        );
        let mut failed = flush;
        failed.failed = true;
        assert_eq!(
            table.copy_flush_bytes(&failed, 0),
            Err(WmoRendererDescriptorCopyError::FailedFlush)
        );
    }
}
