//! # World of Warcraft WMO (World Map Object) Parser
//!
//! This library provides comprehensive support for parsing, editing, validating, and converting
//! World of Warcraft WMO files across all game expansions from Classic to The War Within.
//!
//! ## Features
//!
//! - **Parsing**: Read WMO root and group files with full chunk support
//! - **Validation**: Verify file integrity and format compliance
//! - **Conversion**: Convert between different WoW expansion formats
//! - **Editing**: Modify WMO properties, geometry, and metadata
//! - **Export**: Export to common 3D formats (OBJ/MTL)
//! - **Type Safety**: Strongly typed structures for all WMO components
//!
//! ## Quick Start
//!
//! ```no_run
//! use std::fs::File;
//! use std::io::BufReader;
//! use wow_wmo::{parse_wmo, ParsedWmo};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! // Parse a WMO file
//! let file = File::open("example.wmo")?;
//! let mut reader = BufReader::new(file);
//! let wmo = parse_wmo(&mut reader)?;
//!
//! // Access WMO data based on type
//! match &wmo {
//!     ParsedWmo::Root(root) => {
//!         println!("Root file - Version: {}", root.version);
//!         println!("Groups: {}", root.n_groups);
//!         println!("Materials: {}", root.n_materials);
//!     }
//!     ParsedWmo::Group(group) => {
//!         println!("Group file - Version: {}", group.version);
//!         println!("Vertices: {}", group.n_vertices);
//!         println!("Triangles: {}", group.n_triangles);
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! ## Example: Validating a WMO File
//!
//! ```no_run
//! use std::fs::File;
//! use std::io::BufReader;
//! use wow_wmo::{WmoParser, WmoValidator};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! // Parse the WMO
//! let file = File::open("building.wmo")?;
//! let mut reader = BufReader::new(file);
//! let wmo = WmoParser::new().parse_root(&mut reader)?;
//!
//! // Validate it
//! let validator = WmoValidator::new();
//! let report = validator.validate_root(&wmo)?;
//!
//! if !report.errors.is_empty() {
//!     println!("Validation errors found:");
//!     for error in &report.errors {
//!         println!("  - {:?}", error);
//!     }
//! }
//!
//! if !report.warnings.is_empty() {
//!     println!("Validation warnings:");
//!     for warning in &report.warnings {
//!         println!("  - {:?}", warning);
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! ## Modules
//!
//! - [`chunk`]: Low-level chunk reading/writing functionality
//! - [`parser`]: WMO root file parser
//! - [`group_parser`]: WMO group file parser
//! - [`types`]: Common data types (Vec3, Color, BoundingBox, etc.)
//! - [`wmo_types`]: WMO root file structures
//! - [`wmo_group_types`]: WMO group file structures
//! - [`validator`]: File validation and integrity checking
//! - [`converter`]: Version conversion between expansions
//! - [`editor`]: High-level editing API
//! - [`writer`]: Binary serialization
//! - [`visualizer`]: 3D export functionality
//! - [`version`]: Version detection and feature support
//! - [`error`]: Error types and handling
//!
//! ## Supported Formats
//!
//! This library supports WMO files from all World of Warcraft expansions:
//! - Classic (1.12)
//! - The Burning Crusade (2.4.3)
//! - Wrath of the Lich King (3.3.5)
//! - Cataclysm (4.3.4)
//! - Mists of Pandaria (5.4.8)
//! - Warlords of Draenor (6.2.4)
//! - Legion (7.3.5)
//! - Battle for Azeroth (8.3.7)
//! - Shadowlands (9.2.7)
//! - Dragonflight (10.2.0)
//! - The War Within (11.0+)

pub mod api;
pub mod bsp;
pub mod chunk;
pub mod chunk_discovery;
pub mod chunk_header;
pub mod chunk_id;
pub mod chunks;
pub mod converter;
pub mod doodads;
pub mod error;
pub mod file_type;
pub mod group_parser;
pub mod light_sets;
pub mod liquid;
pub mod mddl;
pub mod model_binding;
pub mod mogx;
pub mod parsed_writer;
pub mod parser;
pub mod paths;
pub mod portal;
pub mod renderer_binding;
pub mod root_parser;
pub mod scene_active_payload;
pub mod scene_active_target;
pub mod scene_bucket;
pub mod scene_container;
pub mod scene_hierarchy;
pub mod scene_list;
pub mod scene_release;
pub mod semantic_diff;
pub mod types;
pub mod validator;
pub mod version;
pub mod version_detection;
pub mod volumes;
pub mod wmo_group_types;
pub mod wmo_types;
pub mod worldmem_lighting;
pub mod writer;

// Additional modules
pub mod editor;
pub mod visualizer;

// Test modules (only compiled for tests)
// #[cfg(test)]
// mod tests;  // Temporarily disabled while refactoring
#[cfg(test)]
mod missing_chunks_test;

pub use converter::{WmoConverter, WmoForeverTables};
pub use semantic_diff::{
    WmoGroupSemanticDiff, WmoRootSemanticDiff, compare_wmo_groups, compare_wmo_roots,
};
pub use editor::WmoEditor;
pub use error::{Result, WmoError};
pub use doodads::{
    DoodadSetMembershipChange, DoodadSetNormalization, WmoDoodadPlacement,
    insert_doodad_definition, insert_doodad_definition_with_file_id,
    normalize_doodad_set_membership, reassign_doodad_set_membership, remove_doodad_definition,
    resolve_doodad_placement,
};
pub use group_parser::{
    PinnedGroupPackedData, PinnedMnlrPreload, PinnedPackedSpan, WMO_ANTIPORTAL_GROUP_FLAGS,
    WmoCollisionMesh, WmoGroupBspMetadata, WmoGroupHeaderInfo, WmoGroupParser,
    apply_wmo_antiportal_group_path, parse_wmo_group_bsp_metadata, parse_wmo_group_header,
    pinned_collision_filter_mask,
};
pub use light_sets::{
    WMO_LIGHT_SET_LIGHT_GAIN, WMO_LIGHT_SET_RANGE_SIZE, WMO_LIGHT_SET_SPOT_BOUND_PADDING,
    WMO_LIGHT_SET_SPOT_HALF_ANGLE_SCALE, WMO_LIGHT_SET_SPOT_LOCAL_FORWARD,
    WMO_LIGHT_SET_VISIBILITY_OFFSET, WmoLightSetLight, WmoLightSetOrientation, WmoLightSetRange,
    WmoLightSetResolution, WmoLightSetResolvedRange, WmoLightSetStream,
    pinned_light_set_cone_bounds_radius, pinned_light_set_cone_half_angle,
    pinned_light_set_light_cone_factor, pinned_light_set_light_contribution,
    pinned_light_set_light_falloff, pinned_light_set_matrix_multiply_3x3,
    pinned_light_set_orientation, pinned_light_set_record_visible,
    pinned_light_set_rotation_forward, pinned_light_set_rotation_matrix, pinned_resolve_light_sets,
};
pub use liquid::{
    MliqVertex, WMO_LIQUID_TILE_SIZE, WmoLiquidMesh, WmoLiquidSurface, parse_liquid_surface,
};
pub use mogx::{
    MOGX_FLAGS2_ATTRIBUTE, MOGX_TRIANGLE_AREA_SCALE, pinned_mogx_attribute,
    pinned_mogx_batch_triangle_areas, pinned_mogx_triangle_area,
};
pub use paths::{group_file_name, group_index_from_file_name};
pub use parsed_writer::{
    to_bytes_group_checked as to_bytes_parsed_group_checked,
    to_bytes_root_checked as to_bytes_parsed_root_checked, write_group as write_parsed_group,
    write_group_checked as write_parsed_group_checked, write_root as write_parsed_root,
    write_root_checked as write_parsed_root_checked,
};
pub use parser::WmoParser;
pub use types::{BoundingBox, Color, Vec3};
pub use validator::{ValidationError, ValidationReport, ValidationWarning, WmoValidator};
pub use version::{WmoFeature, WmoVersion};
pub use visualizer::WmoVisualizer;
// Re-export all types from wmo_types
pub use wmo_types::{
    WmoBlendFactor, WmoBlendMode, WmoBlendOp, WmoBlendState, WmoConvexVolumePlane,
    WmoConvexVolumePlanes, WmoDoodadDef, WmoDoodadSet, WmoFlags, WmoGroupInfo, WmoHeader, WmoLight,
    WmoLightProperties, WmoLightType, WmoMaterial, WmoMaterialFlags, WmoPortal, WmoPortalReference,
    WmoRoot,
};
pub use model_binding::{
    WMO_SCENE_OBJECT_MATERIAL_RESOURCE_OFFSET, WMO_SCENE_OBJECT_MODEL_BINDING_FIELDS,
    WMO_SCENE_OBJECT_MODEL_SUBMIT_ARG_R8, WMO_SCENE_OBJECT_MODEL_SUBMIT_DESCRIPTOR_SIZE,
    WMO_SCENE_OBJECT_MODEL_SUBMIT_ONLY_SLOT, WMO_SCENE_OBJECT_MODEL_SUBMIT_RESERVED,
    WMO_SCENE_OBJECT_MODEL_TABLE_BASE_OFFSET, WMO_SCENE_OBJECT_MODEL_TABLE_ENTRY_STRIDE,
    WmoSceneObjectModelBindDescriptor, WmoSceneObjectModelBindingCall,
    WmoSceneObjectModelBindingError, WmoSceneObjectModelBindingPlan, WmoSceneObjectModelHandle,
    WmoSceneObjectModelInstance, WmoSceneObjectModelMaterial, WmoSceneObjectModelPlanBinding,
    WmoSceneObjectModelSubmitPlan, WmoSceneObjectModelTable, WmoSceneObjectModelTableEntry,
    pinned_scene_object_model_binding, pinned_scene_object_model_binding_from_instance,
    pinned_scene_object_model_submit, pinned_scene_object_model_submit_from_instance,
    pinned_scene_object_model_table_entry, pinned_scene_object_model_table_index,
};
pub use renderer_binding::{
    WMO_RENDERER_BATCH_ACCUMULATOR_OFFSET, WMO_RENDERER_BATCH_BLOCK_BITS_OFFSET,
    WMO_RENDERER_BATCH_BLOCK_INDEX_OFFSET, WMO_RENDERER_BATCH_DIVISORS,
    WMO_RENDERER_BATCH_DIVISOR_TABLE_ADDRESS, WMO_RENDERER_BATCH_GATE_ADDRESS,
    WMO_RENDERER_BATCH_SUBTRAHENDS, WMO_RENDERER_BATCH_SUBTRAHEND_TABLE_ADDRESS,
    WMO_RENDERER_COMMAND_BATCH_SLOT, WMO_RENDERER_COMMAND_BIND_SLOT,
    WMO_RENDERER_COMMAND_FLUSH_SLOT, WMO_RENDERER_COMMAND_SUBMIT_SLOT,
    WMO_RENDERER_D3D12_BARRIER_TYPE_ALIASING, WMO_RENDERER_D3D12_BARRIER_TYPE_TRANSITION,
    WMO_RENDERER_D3D12_BARRIER_TYPE_UAV, WMO_RENDERER_D3D12_CLOSE_SLOT,
    WMO_RENDERER_D3D12_COPY_DESCRIPTORS_SLOT, WMO_RENDERER_D3D12_CREATE_COMMAND_LIST_SLOT,
    WMO_RENDERER_D3D12_DRAW_INSTANCED_SLOT, WMO_RENDERER_D3D12_DRAW_INDEXED_INSTANCED_SLOT,
    WMO_RENDERER_D3D12_EXECUTE_INDIRECT_SLOT, WMO_RENDERER_D3D12_RSSET_SHADING_RATE_IMAGE_SLOT,
    WMO_RENDERER_DEFAULT_OUTPUTS, WMO_RENDERER_DEFAULT_OUTPUT_ONE,
    WMO_RENDERER_DEFAULT_OUTPUT_ZERO, WMO_RENDERER_D3D12_RESOURCE_BARRIER_SLOT,
    WMO_RENDERER_D3D12_RESOURCE_STATE_COMMON, WMO_RENDERER_D3D12_RESOURCE_STATE_COPY_DEST,
    WMO_RENDERER_D3D12_RESOURCE_STATE_COPY_SOURCE, WMO_RENDERER_D3D12_RESOURCE_STATE_DEPTH_READ,
    WMO_RENDERER_D3D12_RESOURCE_STATE_DEPTH_WRITE, WMO_RENDERER_D3D12_RESOURCE_STATE_INDEX_BUFFER,
    WMO_RENDERER_D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    WMO_RENDERER_D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
    WMO_RENDERER_D3D12_RESOURCE_STATE_RENDER_TARGET,
    WMO_RENDERER_D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
    WMO_RENDERER_D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER,
    WMO_RENDERER_D3D12_SET_DESCRIPTOR_HEAPS_SLOT, WMO_RENDERER_D3D12_SET_INDEX_BUFFER_SLOT,
    WMO_RENDERER_D3D12_SET_ROOT_DESCRIPTOR_TABLE_SLOT, WMO_RENDERER_D3D12_SET_VERTEX_BUFFERS_SLOT,
    WMO_RENDERER_DEVICE_COMMAND_LIST_INIT, WMO_RENDERER_DEVICE_COMMAND_LIST_OFFSET,
    WMO_RENDERER_DEVICE_DESCRIPTOR_PREPARE, WMO_RENDERER_DEVICE_FLUSH_ADDRESS,
    WMO_RENDERER_DEVICE_PENDING_ARRAY_OFFSET, WMO_RENDERER_DEVICE_PENDING_COUNT_OFFSET,
    WMO_RENDERER_DEVICE_PENDING_OFFSET, WMO_RENDERER_DEVICE_PREPARE_OFFSET,
    WMO_RENDERER_DEVICE_RESOURCE_QUEUE_OFFSET, WMO_RENDERER_DEVICE_WRAPPER_CTOR,
    WMO_RENDERER_DEVICE_WRAPPER_FACTORY, WMO_RENDERER_DESCRIPTOR_FLUSH_HELPER,
    WMO_RENDERER_DESCRIPTOR_PAGE_ALLOC, WMO_RENDERER_DESCRIPTOR_RING_COMMIT,
    WMO_RENDERER_DEVICE_STATE_8003_BYTE10, WMO_RENDERER_DEVICE_STATE_8003_FN,
    WMO_RENDERER_DEVICE_STATE_8007_BYTE10, WMO_RENDERER_DEVICE_STATE_8007_FN,
    WMO_RENDERER_DEVICE_STATE_BYTE11, WMO_RENDERER_DEVICE_STATE_BYTE12, WMO_RENDERER_NOOP_SLOT_END,
    WMO_RENDERER_NOOP_SLOT_START, WMO_RENDERER_NOOP_THUNK, WMO_RENDERER_D3D12_INTERFACES,
    WMO_RENDERER_D3D12_INTERFACE_COUNT, WMO_RENDERER_D3D12_INTERFACE_OFFSETS,
    WMO_RENDERER_INDEX_BIND_DIRECT, WMO_RENDERER_INDEX_STATE_QUERY_WORD,
    WMO_RENDERER_MODEL_ARRAY_STATE_QUERY_WORD, WMO_RENDERER_MODEL_ARRAY_STATE_TYPE,
    WMO_RENDERER_MODEL_ARRAY_SUBMIT, WMO_RENDERER_MODEL_ARRAY_SUBMIT_HELPER,
    WMO_RENDERER_INDEX_STATE_TYPE, WMO_RENDERER_INDIRECT_PRIMARY, WMO_RENDERER_INDIRECT_SECONDARY,
    WMO_RENDERER_INDIRECT_SIGNATURE_PRIMARY_OFFSET,
    WMO_RENDERER_INDIRECT_SIGNATURE_SECONDARY_OFFSET, WMO_RENDERER_INDIRECT_STATE_DWORD,
    WMO_RENDERER_INDIRECT_STATE_QUERY_WORD, WMO_RENDERER_INDIRECT_STATE_TYPE,
    WMO_RENDERER_INDIRECT_WRAPPER_PRIMARY, WMO_RENDERER_INDIRECT_WRAPPER_SECONDARY,
    WMO_RENDERER_PAIR_BYTE_HIGH_OFFSET, WMO_RENDERER_PAIR_BYTE_OFFSET, WMO_RENDERER_PAIR_BYTES_FN,
    WMO_RENDERER_SLOT_INDIRECT_PRIMARY, WMO_RENDERER_SLOT_INDIRECT_SECONDARY,
    WMO_RENDERER_SLOT_PAIR_BYTES, WMO_RENDERER_SHADING_ENTRY_RECORD_BYTE10,
    WMO_RENDERER_SHADING_RATE_ENABLE_OFFSET, WMO_RENDERER_SHADING_RATE_HELPER,
    WMO_RENDERER_SHADING_RATE_IMAGE, WMO_RENDERER_SHADING_RESOURCE_RECORD_BYTE10,
    WMO_RENDERER_SHADING_RESOURCE_RECORD_BYTE11, WMO_RENDERER_SHADING_RESOURCE_RECORD_BYTE12,
    WMO_RENDERER_SHADING_STATE_QUERY_WORD, WMO_RENDERER_SHADING_STATE_TYPE,
    WMO_RENDERER_SLOT_DEFAULT_OUTPUTS, WMO_RENDERER_SLOT_DEVICE_STATE_8003,
    WMO_RENDERER_SLOT_DEVICE_STATE_8007, WMO_RENDERER_SLOT_MODEL_ARRAY_SUBMIT,
    WMO_RENDERER_DEVICE_WRAPPER_PARENT_OFFSET, WMO_RENDERER_DEVICE_WRAPPER_SIZE,
    WMO_RENDERER_DXGI_FORMAT_R16_UINT, WMO_RENDERER_DXGI_FORMAT_R32_UINT,
    WMO_RENDERER_ENABLE_FLAG_ADDRESS, WMO_RENDERER_FAILURE_FLAGS_OFFSET,
    WMO_RENDERER_FLUSH_CONTEXT_FLAGS_ADDRESS, WMO_RENDERER_FLUSH_CONTEXT_FLAG_20,
    WMO_RENDERER_FLUSH_ENTRY_SIZE, WMO_RENDERER_FLUSH_LOOKUP_TABLE,
    WMO_RENDERER_FLUSH_LOOKUP_TABLE_ADDRESS, WMO_RENDERER_FLUSH_RECORD_SIZE,
    WMO_RENDERER_FLUSH_SELECTOR_HELPER, WMO_RENDERER_FLUSH_TYPE_TABLE,
    WMO_RENDERER_FLUSH_TYPE_TABLE_ADDRESS, WMO_RENDERER_GATE_OBJECT_OFFSET,
    WMO_RENDERER_GATE_PAYLOAD_OFFSET, WMO_RENDERER_GATE_STATE_OFFSET,
    WMO_RENDERER_GATE_TABLE_INDEX_OFFSET, WMO_RENDERER_INTERFACE_DEVICE_OFFSET,
    WMO_RENDERER_INTERFACE_MAIN_OFFSET, WMO_RENDERER_MATERIAL_COMMAND_SIZE,
    WMO_RENDERER_MATERIAL_ID_DEFAULT, WMO_RENDERER_MATERIAL_ID_SUBINDEX_ONE,
    WMO_RENDERER_PARENT_COMMAND_ALLOCATOR_OFFSET, WMO_RENDERER_PARENT_D3D12_DEVICE_OFFSET,
    WMO_RENDERER_PALETTE_LIMIT, WMO_RENDERER_PALETTE_SLOT_STRIDE,
    WMO_RENDERER_PREPARE_ACTIVE_MASK_OFFSET, WMO_RENDERER_PREPARE_COUNTS_POINTER_OFFSET,
    WMO_RENDERER_PREPARE_ENTRIES_POINTER_OFFSET, WMO_RENDERER_PREPARE_FLAGS_OFFSET,
    WMO_RENDERER_PREPARE_PENDING_MASK_OFFSET, WMO_RENDERER_PREPARE_RING0_MASK_OFFSET,
    WMO_RENDERER_PREPARE_RING0_POINTER_OFFSET, WMO_RENDERER_PREPARE_RING1_MASK_OFFSET,
    WMO_RENDERER_PREPARE_RING1_POINTER_OFFSET, WMO_RENDERER_RESOURCE_QUEUE_DEFAULT,
    WMO_RENDERER_RESOURCE_QUEUE_GROWTH, WMO_RENDERER_SLOT_BATCH_DRAW,
    WMO_RENDERER_SLOT_PALETTE_ACQUIRE, WMO_RENDERER_SLOT_PALETTE_COMMIT,
    WMO_RENDERER_SUBMIT_RECORD_SIZE, WMO_RENDERER_TLS_TRACE_SLOT_OFFSET, WMO_RENDERER_VTABLE_BASE,
    WmoRendererBatchDrawCommand, WmoRendererBatchDrawOutcome, WmoRendererBatchGateObject,
    WmoRendererCommandListCreate, WmoRendererCopyDescriptors, WmoRendererD3d12Interface,
    WmoRendererDefaultOutputs, WmoRendererDescriptorCommit, WmoRendererDescriptorFlush,
    WmoRendererDescriptorRing, WmoRendererDeviceFlushOutcome, WmoRendererDevicePrepareOutcome,
    WmoRendererDevicePrepareState, WmoRendererDeviceStateOutcome, WmoRendererDispatchState,
    WmoRendererDrawIndexedInstanced, WmoRendererDrawInstanced, WmoRendererExecuteIndirect,
    WmoRendererFlushRecord, WmoRendererIndexBindOutcome, WmoRendererIndexBufferView,
    WmoRendererIndirectOutcome, WmoRendererMaterialBindCommand, WmoRendererMaterialObject,
    WmoRendererMaterialResource, WmoRendererModelArrayEntry, WmoRendererModelArrayOutcome,
    WmoRendererOptionalResourceState, WmoRendererPaletteAcquireResult, WmoRendererPairBytesOutcome,
    WmoRendererPaletteAllocation, WmoRendererPaletteCommitResult, WmoRendererShadingEntryUpdate,
    WmoRendererShadingRateEntry, WmoRendererShadingRateImage, WmoRendererShadingRateOutcome,
    WmoRendererShadingResourceUpdate, WmoRendererPaletteSlot, WmoRendererPendingCommand,
    WmoRendererPendingObject, WmoRendererPrepareCount, WmoRendererPrepareEntry,
    WmoRendererResourceBarrier, WmoRendererResourceQueue, WmoRendererSetDescriptorHeaps,
    WmoRendererSetGraphicsRootDescriptorTable, WmoRendererStateEntry, WmoRendererStateRecord,
    WmoRendererStateUpdate, WmoRendererSubmitCommand, WmoRendererSubmitDescriptor,
    WmoRendererSubmitObject, WmoRendererSubmitRecord, WmoRendererVertexBufferView,
    pinned_renderer_command_list_create, pinned_renderer_default_outputs,
    pinned_renderer_flush_selector_mask,
};
pub use renderer_binding::{
    WMO_RENDERER_D3D12_GET_DEVICE_REMOVED_REASON_SLOT,
    WMO_RENDERER_D3D12_GET_RESOURCE_ALLOCATION_INFO_SLOT,
    WMO_RENDERER_D3D12_OPEN_SHARED_HANDLE_SLOT, WMO_RENDERER_D3D12_RESOURCE_GET_DESC_SLOT,
    WMO_RENDERER_HRESULT_ACCESS_DENIED, WMO_RENDERER_HRESULT_DEVICE_HUNG,
    WMO_RENDERER_HRESULT_DEVICE_REMOVED, WMO_RENDERER_HRESULT_DEVICE_RESET,
    WMO_RENDERER_HRESULT_DRIVER_INTERNAL_ERROR, WMO_RENDERER_HRESULT_FAIL,
    WMO_RENDERER_HRESULT_INVALID_CALL, WMO_RENDERER_HRESULT_OUT_OF_MEMORY,
    WMO_RENDERER_RESOURCE_ALLOCATION_FIRST_SUBRESOURCE,
    WMO_RENDERER_RESOURCE_ALLOCATION_NUM_SUBRESOURCES, WMO_RENDERER_RESOURCE_CODE_DEVICE_LOST,
    WMO_RENDERER_RESOURCE_CODE_FAIL, WMO_RENDERER_RESOURCE_CODE_OK_400,
    WMO_RENDERER_RESOURCE_CODE_OUT_OF_MEMORY, WMO_RENDERER_RESOURCE_ENTRY_ALLOCATION_SIZE_OFFSET,
    WMO_RENDERER_RESOURCE_ENTRY_COM_OFFSET, WMO_RENDERER_RESOURCE_ENTRY_FLAGS_OFFSET,
    WMO_RENDERER_RESOURCE_ENTRY_HEIGHT_OFFSET, WMO_RENDERER_RESOURCE_ENTRY_LIST_OFFSET,
    WMO_RENDERER_RESOURCE_ENTRY_NODE_OFFSET, WMO_RENDERER_RESOURCE_ENTRY_NODE_SELF_OFFSET,
    WMO_RENDERER_RESOURCE_ENTRY_PACKED_OFFSET, WMO_RENDERER_RESOURCE_ENTRY_SIZE,
    WMO_RENDERER_RESOURCE_ENTRY_WIDTH_OFFSET, WMO_RENDERER_RESOURCE_FORMAT_CODES,
    WMO_RENDERER_RESOURCE_FORMAT_CODE_FN, WMO_RENDERER_RESOURCE_FORMAT_MAX,
    WMO_RENDERER_RESOURCE_HANDLE_BASE, WMO_RENDERER_RESOURCE_IID,
    WMO_RENDERER_RESOURCE_IID_ADDRESS, WMO_RENDERER_RESOURCE_MANAGER_DEVICE_OFFSET,
    WMO_RENDERER_RESOURCE_OPEN_SHARED_FN, WMO_RENDERER_RESOURCE_REGISTER_EXISTING_FN,
    WMO_RENDERER_RESOURCE_REGISTER_FN, WMO_RENDERER_RESOURCE_REGISTRY_BYTES_OFFSET,
    WMO_RENDERER_RESOURCE_REGISTRY_COUNT0_OFFSET, WMO_RENDERER_RESOURCE_REGISTRY_COUNT1_OFFSET,
    WMO_RENDERER_RESOURCE_REGISTRY_LIST0_OFFSET, WMO_RENDERER_RESOURCE_REGISTRY_LIST1_OFFSET,
    WMO_RENDERER_RESOURCE_REGISTRY_LOCK_OFFSET, WMO_RENDERER_RESOURCE_REGISTRY_OFFSET,
    WMO_RENDERER_RESOURCE_VTABLE_ENTRY, WmoRendererPackedResourceDesc, WmoRendererResourceDesc,
    WmoRendererResourceEntry, WmoRendererResourceFailure, WmoRendererResourceOpenOutcome,
    WmoRendererResourceRegisterOutcome, pinned_renderer_open_shared_error_code,
    pinned_renderer_resource_dimension_tag, pinned_renderer_resource_flags_mask,
    pinned_renderer_resource_format_code, pinned_renderer_resource_pack_desc,
    pinned_renderer_resource_sample_count_log2,
};
pub use renderer_binding::{
    WMO_RENDERER_D3D12_CREATE_PLACED_RESOURCE_SLOT, WMO_RENDERER_PLACED_CONVERT_FN,
    WMO_RENDERER_PLACED_FORMAT_TABLE_CLEAR_ADDRESS, WMO_RENDERER_PLACED_FORMAT_TABLE_DEFAULT,
    WMO_RENDERER_PLACED_FORMAT_TABLE_DEFAULT_ADDRESS, WMO_RENDERER_PLACED_FORMAT_TABLE_LEN,
    WMO_RENDERER_PLACED_FORMAT_TABLE_SELECTED, WMO_RENDERER_PLACED_FORMAT_TABLE_SELECTED_ADDRESS,
    WMO_RENDERER_PLACED_LAYOUT_TABLE, WMO_RENDERER_PLACED_LAYOUT_TABLE0_ADDRESS,
    WMO_RENDERER_PLACED_LAYOUT_TABLE0_LEN, WMO_RENDERER_PLACED_LAYOUT_TABLE1_LEN,
    WMO_RENDERER_PLACED_LAYOUT_TABLE_ADDRESS, WMO_RENDERER_PLACED_PACK_FN,
    WMO_RENDERER_RESOURCE_PLACED_FN, WMO_RENDERER_RESOURCE_PLACED_VTABLE_ENTRY,
    WmoRendererClearValue, WmoRendererClearValueKind, WmoRendererD3d12ResourceDesc,
    WmoRendererDescConversion, WmoRendererGameResourceDesc, WmoRendererPlacedResourceOutcome,
    pinned_renderer_format_has_depth_stencil, pinned_renderer_placed_convert,
    pinned_renderer_placed_dimension, pinned_renderer_placed_format_clear,
    pinned_renderer_placed_format_default, pinned_renderer_placed_format_selected,
    pinned_renderer_placed_layout, pinned_renderer_placed_pack,
    pinned_renderer_resource_error_code,
};
pub use renderer_binding::{
    WMO_RENDERER_COMPANION_HEAP_FLAG_FIELD_OFFSET, WMO_RENDERER_COMPANION_VIEW_OBJECT_OFFSET,
    WMO_RENDERER_COMPANION_VIEW_SLOT, WMO_RENDERER_COMPANION_VIEW_TABLE,
    WMO_RENDERER_COMPANION_VIEW_TABLE_ADDRESS, WMO_RENDERER_COMPANION_VIEW_TABLE_LEN,
    WMO_RENDERER_COMPANION_VECTOR4_GROW_FN, WMO_RENDERER_COMPANION_VECTOR8_GROW_FN,
    WMO_RENDERER_D3D12_CREATE_COMMITTED_RESOURCE_SLOT,
    WMO_RENDERER_D3D12_CREATE_RESERVED_RESOURCE_SLOT,
    WMO_RENDERER_D3D12_HEAP_FLAG_CREATE_NOT_ZEROED, WMO_RENDERER_D3D12_HEAP_FLAG_SHARED,
    WMO_RENDERER_D3D12_HEAP_TYPE_DEFAULT, WMO_RENDERER_RESOURCE_COMPANION_BODY_FN,
    WMO_RENDERER_RESOURCE_COMPANION_FN, WMO_RENDERER_RESOURCE_COMPANION_VTABLE_ENTRY,
    WmoRendererCompanionResourceOutcome, WmoRendererHeapProperties,
    WmoRendererResourceCreationPath, pinned_renderer_companion_heap_flags,
    pinned_renderer_companion_view_value,
};
pub use renderer_binding::{
    WMO_RENDERER_FENCE_CALLBACK_OFFSET, WMO_RENDERER_FENCE_CONTEXT_OFFSET,
    WMO_RENDERER_FENCE_EVENT_OFFSET, WMO_RENDERER_FENCE_GET_COMPLETED_SLOT,
    WMO_RENDERER_FENCE_OBJECT_OFFSET, WMO_RENDERER_FENCE_POOL_RELEASE_FN,
    WMO_RENDERER_FENCE_PREPARE_FN, WMO_RENDERER_FENCE_QUEUE_OFFSET,
    WMO_RENDERER_FENCE_RELEASE_POOL_OFFSET, WMO_RENDERER_FENCE_SEQUENCE_OFFSET,
    WMO_RENDERER_FENCE_SET_EVENT_SLOT, WMO_RENDERER_FENCE_STATUS_HRESULT_OFFSET,
    WMO_RENDERER_FENCE_STATUS_PAYLOAD_OFFSET, WMO_RENDERER_FENCE_SYNC_FN,
    WMO_RENDERER_FENCE_WAIT_TIMEOUT_INFINITE, WMO_RENDERER_PREPARE_SOURCE_HANDLE_STRIDE,
    WMO_RENDERER_PREPARE_SOURCE_HANDLES_OFFSET, WMO_RENDERER_QUEUE_SIGNAL_SLOT,
    WmoRendererDescriptorRetryOutcome, WmoRendererFenceSyncInput, WmoRendererFenceSyncOutcome,
    WmoRendererFenceSyncState, WmoRendererReclaimedDescriptorPage,
};
pub use renderer_binding::{
    WMO_RENDERER_DESCRIPTOR_OPAQUE_BYTES, WmoRendererDescriptorByteCopyOutcome,
    WmoRendererDescriptorByteTable, WmoRendererDescriptorCopyError,
};
pub use scene_active_target::{
    WMO_SCENE_ACTIVE_FALLOFF_EPSILON, WMO_SCENE_ACTIVE_PAIR_SMALL_THRESHOLD,
    WMO_SCENE_ACTIVE_PAYLOAD_FACTOR_OFFSET, WMO_SCENE_ACTIVE_SCALE_BYTE_SCALE,
    WMO_SCENE_ACTIVE_SCALE_FULL, WMO_SCENE_ACTIVE_TARGET_BOUND_UPDATE_FLAG,
    WMO_SCENE_ACTIVE_TARGET_CULL_FLAGS_OFFSET, WMO_SCENE_ACTIVE_TARGET_DISTANCE_SKIP_FLAG,
    WMO_SCENE_ACTIVE_TARGET_FLAGS_OFFSET, WMO_SCENE_ACTIVE_TARGET_PAYLOAD_OFFSET,
    WMO_SCENE_ACTIVE_TARGET_POSITION_OFFSET, WMO_SCENE_ACTIVE_TARGET_SCALE_OFFSET,
    WMO_SCENE_ACTIVE_TARGET_STATE_FLAG_OFFSET, WMO_SCENE_ACTIVE_TARGET_STATE_PTR_OFFSET,
    WMO_SCENE_ACTIVE_WORD_FULL_THRESHOLD, WMO_SCENE_ACTIVE_WORD_SCALE, WmoSceneActiveFalloffEntry,
    WmoSceneActiveTarget, WmoSceneActiveTargetEvent, WmoSceneActiveTargetPair,
    WmoSceneActiveTargetResult, WmoSceneActiveTargetState, pinned_scene_active_falloff_factor,
    pinned_scene_active_pair_reserve,
};
pub use scene_active_payload::{
    WMO_SCENE_ACTIVE_PAYLOAD_BOUNDS_GATE_OFFSET, WMO_SCENE_ACTIVE_PAYLOAD_BOUNDS_GROWTH,
    WMO_SCENE_ACTIVE_PAYLOAD_DISTANCE_EPSILON, WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_CLAMP_OFFSET,
    WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_LIMIT, WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_MAX_OFFSET,
    WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_MIN_OFFSET, WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_REQUEST_OFFSET,
    WMO_SCENE_ACTIVE_PAYLOAD_POINTER_GROWTH, WMO_SCENE_ACTIVE_SAMPLE_TABLE,
    WMO_SCENE_ACTIVE_PAYLOAD_SCHEDULE_TABLE, WMO_SCENE_ACTIVE_STATE_FLAGS_OFFSET,
    WMO_SCENE_ACTIVE_STATE_FLAGS_WORD_OFFSET, WMO_SCENE_ACTIVE_STATE_FLAG_REFRESH,
    WMO_SCENE_ACTIVE_STATE_FLAG_SCHEDULE, WMO_SCENE_ACTIVE_STATE_FLAG_SECONDARY,
    WMO_SCENE_ACTIVE_STATE_FLAGS_WORD_PRIMARY, WMO_SCENE_ACTIVE_STATE_FLAGS_WORD_SECONDARY,
    WMO_SCENE_ACTIVE_STATE_KIND_OFFSET, WMO_SCENE_ACTIVE_STATE_RESULT_OFFSET,
    WMO_SCENE_ACTIVE_STATE_TIMER_BASE_OFFSET, WMO_SCENE_ACTIVE_STATE_TIMER_CLAMP,
    WMO_SCENE_ACTIVE_STATE_TIMER_OFFSET, WMO_SCENE_ACTIVE_STATE_TIMER_SPAN_OFFSET,
    WMO_SCENE_ACTIVE_STATE_WORD_2_OFFSET, WmoSceneActivePayload,
    WmoSceneActivePayloadBoundsManager, WmoSceneActivePayloadBoundsResult,
    WmoSceneActivePayloadContext, WmoSceneActivePayloadOwner, WmoSceneActivePayloadPredicate,
    WmoSceneActivePayloadQuery, WmoSceneActivePayloadRuntime, WmoSceneActivePayloadSampleState,
    WmoSceneActivePayloadScaleResult, WmoSceneActivePayloadState, WmoSceneActiveStateUpdateResult,
    pinned_scene_active_payload_apply_scale, pinned_scene_active_payload_bounds_reserve,
    pinned_scene_active_payload_bounds_update, pinned_scene_active_payload_lod_apply,
    pinned_scene_active_payload_pointer_reserve, pinned_scene_active_payload_sample,
    pinned_scene_active_payload_state_update,
};
pub use scene_bucket::{
    WMO_SCENE_BUCKET_BIND_ACCEPT_WORD, WMO_SCENE_BUCKET_BIND_SCORE_FACTOR,
    WMO_SCENE_BUCKET_CAPACITY, WMO_SCENE_BUCKET_COUNT_OFFSET,
    WMO_SCENE_BUCKET_DEFAULT_PAYLOAD_FLAG, WMO_SCENE_BUCKET_NEXT_OFFSET,
    WMO_SCENE_BUCKET_RECORD_FLAG_BOUND, WMO_SCENE_BUCKET_SIZE, WMO_SCENE_BUCKET_SLOT_BITSET_OFFSET,
    WMO_SCENE_BUCKET_SLOT_BITSET_SIZE, WMO_SCENE_BUCKET_SLOT_BOUNDS_OFFSET,
    WMO_SCENE_BUCKET_SLOT_CONTAINER_OFFSET, WMO_SCENE_BUCKET_SLOT_FLAG_BOUND,
    WMO_SCENE_BUCKET_SLOT_FLAG_MODE_TWO, WMO_SCENE_BUCKET_SLOT_FLAGS_OFFSET,
    WMO_SCENE_BUCKET_SLOT_PAYLOAD_OFFSET, WMO_SCENE_BUCKET_SLOT_RECORD_OFFSET,
    WMO_SCENE_BUCKET_SLOT_RECORD_SIZE, WMO_SCENE_BUCKET_SLOT_SCORE_OFFSET,
    WMO_SCENE_BUCKET_SLOT_WORD_LOW_OFFSET, WMO_SCENE_BUCKET_SLOT_WORD_OFFSET,
    WMO_SCENE_BUCKET_SLOT_WORD_STAMP_OFFSET, WMO_SCENE_BUCKET_SLOT_WORD_TARGET_OFFSET,
    WMO_SCENE_BUCKET_SOURCE_ENTRY_STRIDE, WMO_SCENE_BUCKET_SOURCE_RECORD_RANGE_FLAG,
    WMO_SCENE_BUCKET_SOURCE_RECORD_SKIP_FLAG, WMO_SCENE_BUCKET_SOURCE_RECORD_STRIDE,
    WmoSceneBucket, WmoSceneBucketBindingContext, WmoSceneBucketBindingResult,
    WmoSceneBucketBuildResult, WmoSceneBucketContainerDescriptor, WmoSceneBucketDecayResult,
    WmoSceneBucketDecaySlot, WmoSceneBucketSlot, WmoSceneBucketSlotBinding, WmoSceneBucketSource,
    WmoSceneBucketSourceEntry, WmoSceneBucketSourceRange, WmoSceneBucketSourceRecord,
    pinned_scene_bucket_bind, pinned_scene_bucket_decay, pinned_scene_bucket_populate,
};
pub use scene_container::{
    WMO_SCENE_CANDIDATE_ENTRY_SIZE, WMO_SCENE_CANDIDATE_SIZE, WMO_SCENE_CONTAINER_DEG_TO_RAD,
    WMO_SCENE_CONTAINER_DESC_FLAG_0X10, WMO_SCENE_CONTAINER_DESC_FLAG_0X20,
    WMO_SCENE_CONTAINER_DESC_FLAG_EXTRA, WMO_SCENE_CONTAINER_DESC_FLAG_SCALE,
    WMO_SCENE_CONTAINER_DESC_FLAG_SCALE_DEFAULT, WMO_SCENE_CONTAINER_FLAG_AC_SELECTED,
    WMO_SCENE_CONTAINER_FLAG_DRAWABLE, WMO_SCENE_CONTAINER_FLAG_EXTRA_800000,
    WMO_SCENE_CONTAINER_FLAG_MODE_TWO, WMO_SCENE_CONTAINER_INITIAL_FLAG_DWORD,
    WMO_SCENE_CONTAINER_OBJECT_FLAGS, WMO_SCENE_CONTAINER_PI, WMO_SCENE_CONTAINER_SCALE_EPSILON,
    WMO_SCENE_CONTAINER_SCALE_STEP, WMO_SCENE_CONTAINER_SIZE,
    WMO_SCENE_VISIBILITY_CANDIDATE_DEEP_FLAG, WMO_SCENE_VISIBILITY_CANDIDATE_FILTER_MASK,
    WMO_SCENE_VISIBILITY_SIZE, WmoSceneContainer, WmoSceneContainerCandidate,
    WmoSceneContainerCandidateEntry, WmoSceneContainerCandidatePopulateResult,
    WmoSceneContainerCreateResult, WmoSceneContainerCreationContext, WmoSceneContainerRegistry,
    WmoSceneContainerVisibility, WmoSceneVisibilityAssociatedObject, WmoSceneVisibilityObject,
    WmoSceneVisibilityRegistry, WmoSceneVisibilityValue, pinned_scene_container_create,
    pinned_scene_container_hash, pinned_scene_container_populate_candidates,
    pinned_scene_container_transform, pinned_scene_transform_bounds, pinned_scene_visibility_hash,
    pinned_scene_visibility_lookup, pinned_scene_visibility_resolve,
};
pub use scene_release::{
    WMO_SCENE_HANDLE_ENTRY_STRIDE, WMO_SCENE_HANDLE_SLOT_RELEASED, WMO_SCENE_RELEASE_NODE_C0_FLAG,
    WMO_SCENE_RELEASE_OWNER_ENTRY_COUNT, WmoSceneHandleSlot, WmoSceneHandleTable,
    WmoSceneNodeReleaseResult, WmoSceneReleaseNode, WmoSceneReleaseOwner,
    WmoSceneReleaseOwnerEntry, pinned_scene_node_release,
};
pub use scene_hierarchy::{
    WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_BOUND, WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_LOCKED,
    WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_MERGED, WMO_SCENE_HIERARCHY_CONTAINER_FLAG_BYTE_OFFSET,
    WMO_SCENE_HIERARCHY_CONTAINER_FLAG_MERGE, WMO_SCENE_HIERARCHY_NODE_FLAG_MERGED,
    WMO_SCENE_HIERARCHY_ACTIVE_CULL_MASK_BITS, WMO_SCENE_HIERARCHY_ACTIVE_MASK_NORMAL,
    WMO_SCENE_HIERARCHY_ACTIVE_MASK_SMALL, WMO_SCENE_HIERARCHY_BUCKET_COUNT_OFFSET,
    WMO_SCENE_HIERARCHY_BUCKET_ENTRY_BOUNDS_OFFSET, WMO_SCENE_HIERARCHY_BUCKET_ENTRY_BOUNDS_STRIDE,
    WMO_SCENE_HIERARCHY_BUCKET_ENTRY_CONTAINER_OFFSET,
    WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAGS_OFFSET, WMO_SCENE_HIERARCHY_BUCKET_ENTRY_WORD_OFFSET,
    WMO_SCENE_HIERARCHY_BUCKET_ENTRY_WORD_STRIDE, WMO_SCENE_HIERARCHY_BUCKET_NEXT_OFFSET,
    WMO_SCENE_HIERARCHY_CONTAINER_ACTIVE_FRAME_OFFSET, WMO_SCENE_HIERARCHY_CONTAINER_BOUNDS_OFFSET,
    WMO_SCENE_HIERARCHY_CONTAINER_CANDIDATE_COUNT_OFFSET,
    WMO_SCENE_HIERARCHY_CONTAINER_CANDIDATE_PTR_OFFSET,
    WMO_SCENE_HIERARCHY_CONTAINER_CULL_MASK_OFFSET,
    WMO_SCENE_HIERARCHY_CONTAINER_VISIBILITY_PTR_OFFSET,
    WMO_SCENE_HIERARCHY_CONTAINER_WORD_CC_OFFSET, WMO_SCENE_HIERARCHY_CONTAINER_WORD_CE_OFFSET,
    WMO_SCENE_HIERARCHY_NODE_BOUNDS_MAX_OFFSET, WMO_SCENE_HIERARCHY_NODE_BOUNDS_MIN_OFFSET,
    WMO_SCENE_HIERARCHY_NODE_BRANCH_A_FLAG, WMO_SCENE_HIERARCHY_NODE_BRANCH_B_FLAG,
    WMO_SCENE_HIERARCHY_NODE_BUCKET_PTR_OFFSET, WMO_SCENE_HIERARCHY_NODE_CULL_FLAG,
    WMO_SCENE_HIERARCHY_NODE_CULL_FLAGS_OFFSET, WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
    WMO_SCENE_HIERARCHY_NODE_FLAGS_OFFSET, WMO_SCENE_HIERARCHY_NODE_NEXT_LINK_OFFSET,
    WMO_SCENE_HIERARCHY_NODE_SOURCE_LIST_PTR_OFFSET, WMO_SCENE_HIERARCHY_ROOT_NEXT_OFFSET,
    WMO_SCENE_HIERARCHY_ROOT_TAGGED_POINTER_OFFSET,
    WMO_SCENE_HIERARCHY_TAGGED_POINTER_TERMINAL_BIT, WMO_SCENE_HIERARCHY_NODE_TIMESTAMP_OFFSET,
    WMO_SCENE_HIERARCHY_QUERY_ENABLE_FLAG, WMO_SCENE_HIERARCHY_QUERY_VOLUME_OFFSET,
    WMO_SCENE_HIERARCHY_SOURCE_CHILD_BOUNDS_OFFSET, WMO_SCENE_HIERARCHY_SOURCE_CHILD_BOUNDS_STRIDE,
    WMO_SCENE_HIERARCHY_SOURCE_CHILD_COUNT_OFFSET, WMO_SCENE_HIERARCHY_SOURCE_CHILD_FLAGS_OFFSET,
    WMO_SCENE_HIERARCHY_SOURCE_CHILD_WORD_OFFSET, WMO_SCENE_HIERARCHY_SOURCE_CHILD_WORD_STRIDE,
    WMO_SCENE_HIERARCHY_VISIBILITY_FLAGS_OFFSET, WMO_SCENE_HIERARCHY_VISIBILITY_MASK_PTR_OFFSET,
    WMO_SCENE_HIERARCHY_VISIBILITY_STATE_PTR_OFFSET,
    WMO_SCENE_HIERARCHY_WORKER_ACTIVE_COUNT_OFFSET, WMO_SCENE_HIERARCHY_WORKER_ACTIVE_PTR_OFFSET,
    WMO_SCENE_HIERARCHY_WORKER_FLAG_BRANCH_A, WMO_SCENE_HIERARCHY_WORKER_FLAG_BRANCH_B,
    WMO_SCENE_HIERARCHY_WORKER_FRAME_VERSION_OFFSET, WmoSceneActiveContext, WmoSceneActiveResult,
    WmoSceneActiveSourceSelection, WmoSceneHierarchyBucket, WmoSceneHierarchyBucketMergeResult,
    WmoSceneHierarchyBucketEntry, WmoSceneHierarchyContainer, WmoSceneHierarchyNode,
    WmoSceneHierarchyResult, WmoSceneHierarchySelection, WmoSceneHierarchySourceChild,
    WmoSceneHierarchySourceDecayChild, WmoSceneHierarchySourceDecayResult,
    WmoSceneHierarchySourceObject, WmoSceneHierarchyTaggedChain, WmoSceneHierarchyTaggedError,
    pinned_scene_active_rebuild, pinned_scene_active_rebuild_with_targets,
    pinned_scene_active_rebuild_with_targets_and_payload, pinned_scene_hierarchy_collect,
    pinned_scene_hierarchy_merge_containers, pinned_scene_hierarchy_source_decay,
    pinned_scene_hierarchy_query_volume_positive, pinned_scene_hierarchy_tagged_chain,
    pinned_scene_hierarchy_tagged_next_address, pinned_scene_hierarchy_tagged_pointer_terminal,
};
pub use scene_list::{
    WMO_SCENE_LIST_DESCRIPTOR_BOUNDS_MAX_OFFSET, WMO_SCENE_LIST_DESCRIPTOR_BOUNDS_MIN_OFFSET,
    WMO_SCENE_LIST_DESCRIPTOR_MODEL_PTR_ARRAY_OFFSET, WMO_SCENE_LIST_DESCRIPTOR_MODEL_SLOT_OFFSET,
    WMO_SCENE_LIST_DESCRIPTOR_SCENE_FLAGS_OFFSET, WMO_SCENE_LIST_DESCRIPTOR_VISIT_STAMP_OFFSET,
    WMO_SCENE_LIST_MODEL_INSTANCE_BATCH_COUNT_OFFSET, WMO_SCENE_LIST_MODEL_INSTANCE_SENTINEL,
    WMO_SCENE_LIST_MODEL_INSTANCE_SLOT_WORD_OFFSET, WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE,
    WMO_SCENE_LIST_VECTOR_CAPACITY_OFFSET, WMO_SCENE_LIST_VECTOR_COUNT_OFFSET,
    WMO_SCENE_LIST_VECTOR_GROWTH_OFFSET, WMO_SCENE_LIST_VECTOR_PTR_OFFSET,
    WMO_SCENE_LIST_VECTOR_SMALL_THRESHOLD, WMO_SCENE_LIST_VISIBILITY_GATE_FLAG,
    WMO_SCENE_LIST_VISIBILITY_MASK_BIT, WMO_SCENE_LIST_VISIBILITY_STATE_MASK, WmoSceneListBounds,
    WmoSceneListCandidate, WmoSceneListError, WmoSceneListSelection, WmoSceneListVisibilityFilter,
    pinned_scene_list_populate, pinned_scene_list_vector_reserve,
};
pub use volumes::{
    WMO_MFBR_CONSUMER_PRESENT, WMO_MPVD_DIRECTION_EPSILON, WMO_MPVD_DIRECTION_EPSILON_SQ,
    WMO_MPVD_MODEL_BATCH_COUNT_OFFSET, WMO_MPVD_MODEL_BATCH_DWORD_OFFSET,
    WMO_MPVD_MODEL_BATCH_FLAGS_OFFSET, WMO_MPVD_MODEL_BATCH_HEADER_SIZE,
    WMO_MPVD_MODEL_BATCH_MATERIAL_OFFSET, WMO_MPVD_MODEL_BATCH_MATERIAL_WORD_OFFSET,
    WMO_MPVD_MODEL_BATCH_MAX_INDEX_OFFSET, WMO_MPVD_MODEL_BATCH_MIN_INDEX_OFFSET,
    WMO_MPVD_MODEL_BATCH_START_INDEX_OFFSET, WMO_MPVD_MODEL_BATCH_STRIDE,
    WMO_MPVD_MODEL_BATCH_WORD_OFFSET, WMO_MPVD_MODEL_INSTANCE_BATCH_COUNT_OFFSET,
    WMO_MPVD_MODEL_INSTANCE_BATCH_PTR_OFFSET, WMO_MPVD_MODEL_INSTANCE_HANDLE_PTR_OFFSET,
    WMO_MPVD_MODEL_INSTANCE_INDEX_OFFSET, WMO_MPVD_MODEL_INSTANCE_MATERIAL_PTR_OFFSET,
    WMO_MPVD_MODEL_INSTANCE_SUB_INDEX_OFFSET, WMO_MPVD_MODEL_PALETTE_MATRICES,
    WMO_MPVD_RENDERER_PALETTE_INDEX, WMO_MPVD_SCENE_ANIMATION_KEY_OFFSET,
    WMO_MPVD_SCENE_ANIMATION_KEY_STRIDE, WMO_MPVD_SCENE_ANIMATION_MAX_KEYS,
    WMO_MPVD_SCENE_ANIMATION_RANDOM_SCALE, WMO_MPVD_SCENE_ANIMATION_RNG_MIDDLE,
    WMO_MPVD_SCENE_ANIMATION_RNG_TWIST, WMO_MPVD_SCENE_ANIMATION_RNG_UPPER_MASK,
    WMO_MPVD_SCENE_ANIMATION_RNG_WORDS, WMO_MPVD_SCENE_ANIMATION_STATE_PTR_OFFSET,
    WMO_MPVD_SCENE_ANIMATION_STATE_STRIDE, WMO_MPVD_SCENE_FADE_DISTANCE_SCALE,
    WMO_MPVD_SCENE_FADE_EPSILON_SQ, WMO_MPVD_SCENE_FADE_EXTENT_OFFSET,
    WMO_MPVD_SCENE_FADE_MIN_RADIUS, WMO_MPVD_SCENE_FADE_STATE2_SCALE,
    WMO_MPVD_SCENE_FADE_STEP_SCALE, WMO_MPVD_SCENE_FLAG_FADE_ADJUST,
    WMO_MPVD_SCENE_PARENT_CODE_OFFSET, WMO_MPVD_SCENE_PARENT_PTR_OFFSET,
    WMO_MPVD_SCENE_STATE_ID_OFFSET, WMO_MPVD_SCENE_VISIBILITY_FACTOR_OFFSET,
    WMO_MPVD_SCENE_VISIBILITY_MATRIX_OFFSET, WMO_MPVD_RENDERER_PALETTE_RANGE,
    WMO_MPVD_RENDERER_SLOT_BATCH_DRAW, WMO_MPVD_RENDERER_SLOT_MODEL_BIND,
    WMO_MPVD_RENDERER_SLOT_MODEL_SELECT, WMO_MPVD_RENDERER_SLOT_MODEL_SUBMIT,
    WMO_MPVD_RENDERER_SLOT_PALETTE_ACQUIRE, WMO_MPVD_RENDERER_SLOT_PALETTE_COMMIT,
    WMO_MPVD_SCENE_OBJECT_PARENT_PTR_OFFSET, WMO_MPVD_SCENE_OBJECT_SCENE_MATRIX_OFFSET,
    WMO_MPVD_DIRECTION_MODE_OFFSET, WMO_MPVD_FLAG_STATIC, WMO_MPVD_GROUP_COUNT_OFFSET,
    WMO_MPVD_GROUP_DIRECTION_OFFSET, WMO_MPVD_GROUP_FLAG_DIRECTION_AUX,
    WMO_MPVD_GROUP_FLAG_DIRECTION_LINK, WMO_MPVD_GROUP_FLAG_DIRECTION_SOURCE,
    WMO_MPVD_GROUP_FLAG_DIRECTION_STOP, WMO_MPVD_GROUP_SIZE, WMO_MPVD_HEADER_SIZE,
    WMO_MPVD_MAX_GROUPS, WMO_MPVD_ROOT_WEATHER_RECORD_MASK, WMO_MPVD_ROTATION_OFFSET,
    WMO_MPVD_SIZE_OFFSET, WMO_MPVD_STATIC_SCALE_EPSILON, WMO_MPVD_WEATHER_GRID_ORIGIN,
    WMO_MPVD_WEATHER_GRID_SCALE, WMO_MPVD_WEATHER_GRID_WORDS_PER_CELL, WMO_MPVD_WEATHER_AUX_TIMER,
    WMO_MPVD_GROUP_SMOOTH_GAIN, WMO_MPVD_GROUP_SMOOTH_STEP_CAP, WMO_MPVD_RENDER_FLAG_LIST_A,
    WMO_MPVD_RENDER_FLAG_LIST_B, WMO_MPVD_RENDER_FLAG_LIST_C, WMO_MPVD_SCENE_OBJECT_FLAG_A,
    WMO_MPVD_SCENE_OBJECT_FLAG_B_MASK, WMO_MPVD_SCENE_Z_BOUND, WMO_MPVD_WEATHER_PARTICLE_MAX,
    WMO_MPVD_WEATHER_PARTICLE_MIN, WMO_MPVD_WEATHER_RECORD_SIZE, WMO_MPVD_WEATHER_RESET_TICKS,
    WmoAmbientPackedColorResult, WmoAmbientVolumeBlend, WmoAmbientVolumeSample,
    WmoAmbientVolumeSource, WmoMatrix4, WmoParticulateGridBitmap, WmoParticulateGroup,
    WmoParticulateSceneList, WmoParticulateUpdateState, WmoParticulateVolume,
    WmoParticulateVolumeSelection, WmoParticulateGroupAnimationState, WmoParticulateWeatherRecord,
    WmoSceneAnimationKey, WmoSceneAnimationRng, WmoSceneObjectDrawCall, WmoSceneObjectDrawPlan,
    WmoSceneObjectModelBatch, pinned_ambient_base_blend_weight,
    pinned_evaluate_ambient_packed_colors, pinned_evaluate_ambient_volumes, pinned_group_fog_refs,
    pinned_pack_color_lerp_bgra, pinned_particulate_euler_quaternion,
    pinned_particulate_quaternion_matrix, pinned_particulate_render_branches,
    pinned_particulate_scene_grid_coordinate, pinned_particulate_select_scene_object,
    pinned_particulate_static_transform, pinned_particulate_volume_bounds,
    pinned_particulate_volume_bounds_with_placement, pinned_particulate_volume_half_extent,
    pinned_particulate_weather_record, pinned_particulate_wind_direction,
    pinned_resolve_particulate_volumes, pinned_resolve_volume_refs, pinned_scene_filter_allows,
    pinned_scene_object_draw_plan, pinned_scene_object_draw_plan_with_model_binding,
    pinned_scene_object_model_batches, pinned_scene_visibility_fade,
    pinned_scene_object_model_matrix, pinned_sin_cos_f32, pinned_sin_cos_pair_f32, pinned_sin_f32,
    pinned_transform_unit_box,
};
pub use worldmem_lighting::{
    WORLDMEM_DEFAULT_DIRECTION, WORLDMEM_DIRECTION_EPSILON_SQ, WORLDMEM_FLAG_BASE_VECTOR,
    WORLDMEM_FLAG_FINAL_DIRECTION, WORLDMEM_FLAG_LIGHT_SAMPLE, WORLDMEM_FLAG_RENDER_2000_0000,
    WORLDMEM_FLAGS2_BASE_SAMPLE, WORLDMEM_FLAGS2_CACHED, WORLDMEM_FLAGS2_MDAL,
    WORLDMEM_FLAGS2_PROMOTE_SAMPLE, WORLDMEM_FLAGS2_RENDER_BIT0, WORLDMEM_FLAGS2_RENDER_BIT9,
    WORLDMEM_GAMMA_EXPONENT, WORLDMEM_HSV_VALUE_FLOOR, WORLDMEM_ONE_OVER_255,
    WorldMemLightingInput, WorldMemLightingState, apply_pinned_worldmem_group_lighting,
    pinned_modd_render_state_bit_800, pinned_worldmem_flags_from_modd_flags,
    pinned_worldmem_light_index_from_selector,
};

// Re-export all types from wmo_group_types (except WmoGroupFlags which conflicts)
pub use wmo_group_types::{
    TexCoord, WmoBatch, WmoBspNode, WmoGroup, WmoGroupFlags, WmoGroupHeader, WmoLiquid,
    WmoLiquidVertex, WmoMaterialInfo, WmoPlane,
};
pub use writer::WmoWriter;

// Portal culling exports
pub use portal::{
    AABB, Axis, ConvexHull, GroupLocationData, GroupPortalInfo, Plane, Portal, PortalCuller,
    PortalRef, VisibilityResult, WmoGroupLocator,
};

// BSP tree exports
pub use bsp::{
    BspAxisType, BspNodeExt, BspTree, WmoBspAxis, WmoBspRayHit, WmoBspSplitNode, WmoBspTree,
    point_in_group,
};

/// Re-export of chunk-related types
pub use chunk::Chunk;
pub use chunk_header::ChunkHeader;
pub use chunk_id::ChunkId;

/// Re-export API types from our binrw implementation
pub use api::{ParseResult, ParsedWmo, discover_wmo_chunks, parse_wmo, parse_wmo_with_metadata};
pub use root_parser::{
    ResolvedWmoMaterial, ResolvedWmoMaterialLayer, WMO_SHADER_COMBINATION_TABLE, WmoTextureMapping,
    apply_wmo_mocv_color_adjustment, wmo_shader_combination, wmo_shader_texture_count,
    wmo_specular_texture_name,
};
pub use chunks::{
    MOPL_TERRAIN_CLIP_EPSILON, MOPL_TERRAIN_CLIP_PLANE_COUNT, MOPL_TERRAIN_VERTEX_COUNT, MavdEntry,
    MbvdEntry, MpvdEntry, WMO_MOMT_TEXTURE_SLOT_COUNT, WMO_MOMT_TEXTURE_SLOT_OFFSETS,
    WMO_BVH_HEADER_SIZE, WMO_BVH_NODE_SIZE, WMO_MPVD_RECORD_SIZE, WmoBvhBlockDescriptor, WmoBvhHit,
    WmoBvhLeafNode, WmoBvhNodeEntry, WmoBvhTreeStats, WmoBvhWideNode, WmoCutPlane, WmoGroupBvh,
    WmoGroupBvhNode, pinned_mopl_terrain_hole_mask, ray_aabb_interval, ray_intersects_aabb,
};

// Internal parsers are accessed via the ParsedWmo enum from api module

// Validation and conversion functionality will use the new parser
// These can be implemented later when the legacy structures are removed
