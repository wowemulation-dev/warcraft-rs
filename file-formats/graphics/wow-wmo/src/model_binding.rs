//! Pinned scene-object model-instance binding descriptor.
//!
//! Reconstructed from `0x141bd2eb0`: the binding helper reads the model
//! index byte `+0x1e0`, sub-index byte `+0x1e1`, handle pointer at
//! `+0x1b8`, material pointer at `+0x1c0`, then calls the renderer
//! vtable `+0x188` (bind model) and `+0x180` (submit model) with a
//! 24-byte descriptor.
//!
//! Descriptor layout on the stack at `[rsp+0x20..0x38]`:
//!
//! - `+0x00`: qword handle pointer (`[[instance+0x1b8]]`);
//! - `+0x08`: qword model-table entry (`[table + model_index*24 + 0x248]`);
//! - `+0x10`: reserved dword `0`;
//! - `+0x14`: dword handle state (`[handle]`).
//!
//! The bind call passes `material_resource` from `[material+0x08]` and
//! sub-index byte; the submit call passes `rdx = 0`, `r8d = 1`, and the
//! descriptor pointer.

use crate::volumes::{
    WMO_MPVD_MODEL_INSTANCE_HANDLE_PTR_OFFSET, WMO_MPVD_MODEL_INSTANCE_INDEX_OFFSET,
    WMO_MPVD_MODEL_INSTANCE_MATERIAL_PTR_OFFSET, WMO_MPVD_MODEL_INSTANCE_SUB_INDEX_OFFSET,
    WMO_MPVD_RENDERER_SLOT_MODEL_BIND, WMO_MPVD_RENDERER_SLOT_MODEL_SUBMIT,
};

/// Model table base offset used by `0x141bd2efa`.
pub const WMO_SCENE_OBJECT_MODEL_TABLE_BASE_OFFSET: usize = 0x248;
/// Model table entry stride (`24` bytes, passed through `model_index * 3`).
pub const WMO_SCENE_OBJECT_MODEL_TABLE_ENTRY_STRIDE: usize = 0x18;
/// Material resource field offset read from `[instance+0x1c0]`.
pub const WMO_SCENE_OBJECT_MATERIAL_RESOURCE_OFFSET: usize = 0x08;
/// Submit-model descriptor size in bytes.
pub const WMO_SCENE_OBJECT_MODEL_SUBMIT_DESCRIPTOR_SIZE: usize = 0x18;
/// Submit-model reserved dword value written at descriptor `+0x10`.
pub const WMO_SCENE_OBJECT_MODEL_SUBMIT_RESERVED: u32 = 0;
/// Submit-model `r8d` argument value at `0x141bd2f1b`.
pub const WMO_SCENE_OBJECT_MODEL_SUBMIT_ARG_R8: u32 = 1;

/// Submit-only helper (`0x141bd2f50`) described in the binding slice.
pub const WMO_SCENE_OBJECT_MODEL_SUBMIT_ONLY_SLOT: usize = 0x180;

/// Typed model handle target (`[instance+0x1b8] -> {handle, state}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneObjectModelHandle {
    /// First qword at the handle target, copied to descriptor `+0x00`.
    pub handle: u64,
    /// First dword at the handle target, copied to descriptor `+0x14`.
    pub state: u32,
}

/// Typed material target (`[instance+0x1c0] -> resource at +0x08`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneObjectModelMaterial {
    /// Material resource qword at material `+0x08` (`0x141bd2ed5`).
    pub resource: u64,
}

/// One `24`-byte model-table row; the binding path reads qword 0 at
/// `[table + model_index*24 + 0x248]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneObjectModelTableEntry {
    pub qwords: [u64; 3],
}

/// Typed model-instance fields consumed by `0x141bd2eb0` and
/// `0x141bd2f50`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneObjectModelInstance {
    pub model_index: u8,
    pub sub_index: u8,
    /// Optional handle target; `None` fails binding/submit resolution.
    pub handle: Option<WmoSceneObjectModelHandle>,
    /// Optional material target; required for `0x141bd2eb0` only.
    pub material: Option<WmoSceneObjectModelMaterial>,
}

/// Resolution errors for typed binding helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoSceneObjectModelBindingError {
    MissingHandle,
    MissingMaterial,
    MissingModelTableEntry,
}

/// Typed model table indexed by `model_index` with 24-byte stride.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoSceneObjectModelTable {
    pub entries: Vec<WmoSceneObjectModelTableEntry>,
}

impl WmoSceneObjectModelTable {
    /// Resolve qword 0 from the model-table row for `model_index`.
    #[must_use]
    pub fn entry_word(&self, model_index: u8) -> Option<u64> {
        self.entries
            .get(model_index as usize)
            .map(|entry| entry.qwords[0])
    }
}

/// Typed plan for the submit-only path `0x141bd2f50`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoSceneObjectModelSubmitPlan {
    pub model_index: u8,
    pub model_table_index: usize,
    pub submit_model_slot: usize,
    pub submit_arg_rdx: u64,
    pub submit_arg_r8: u32,
    pub submit_descriptor: WmoSceneObjectModelBindDescriptor,
}

/// Ordered renderer calls reconstructed from the binding helpers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoSceneObjectModelBindingCall {
    Bind {
        slot: usize,
        material_resource: u64,
        sub_index: u8,
    },
    Submit {
        slot: usize,
        arg_rdx: u64,
        arg_r8: u32,
        descriptor: WmoSceneObjectModelBindDescriptor,
    },
}

/// Plan mode attached to a scene-object draw plan.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WmoSceneObjectModelPlanBinding {
    #[default]
    Unspecified,
    BindAndSubmit(WmoSceneObjectModelBindingPlan),
    SubmitOnly(WmoSceneObjectModelSubmitPlan),
}

/// 24-byte submit-model descriptor passed to renderer vtable `+0x180`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneObjectModelBindDescriptor {
    pub handle: u64,
    pub model_table_entry: u64,
    pub reserved: u32,
    pub handle_state: u32,
}

/// Typed binding plan produced from one model instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoSceneObjectModelBindingPlan {
    pub model_index: u8,
    pub sub_index: u8,
    pub model_table_index: usize,
    pub bind_model_slot: usize,
    pub bind_material_resource: u64,
    pub submit_model_slot: usize,
    pub submit_arg_rdx: u64,
    pub submit_arg_r8: u32,
    pub submit_descriptor: WmoSceneObjectModelBindDescriptor,
}

/// Resolve the model-table entry index (`model_index * 3`) used by
/// `0x141bd2f05`.
#[must_use]
pub const fn pinned_scene_object_model_table_index(model_index: u8) -> usize {
    (model_index as usize) * 3
}

/// Build the typed binding plan for `0x141bd2eb0`.
///
/// `handle` is the qword read from the pointer target at
/// `[instance+0x1b8]`; `handle_state` is the dword read from `[handle]`;
/// `material_resource` is the qword read from `[material+0x08]`; and
/// `model_table_entry` is the qword at global model table
/// `[table + model_index * 24 + 0x248]`.
#[must_use]
pub fn pinned_scene_object_model_binding(
    model_index: u8,
    sub_index: u8,
    handle: u64,
    handle_state: u32,
    material_resource: u64,
    model_table_entry: u64,
) -> WmoSceneObjectModelBindingPlan {
    WmoSceneObjectModelBindingPlan {
        model_index,
        sub_index,
        model_table_index: pinned_scene_object_model_table_index(model_index),
        bind_model_slot: WMO_MPVD_RENDERER_SLOT_MODEL_BIND,
        bind_material_resource: material_resource,
        submit_model_slot: WMO_MPVD_RENDERER_SLOT_MODEL_SUBMIT,
        submit_arg_rdx: 0,
        submit_arg_r8: WMO_SCENE_OBJECT_MODEL_SUBMIT_ARG_R8,
        submit_descriptor: WmoSceneObjectModelBindDescriptor {
            handle,
            model_table_entry,
            reserved: WMO_SCENE_OBJECT_MODEL_SUBMIT_RESERVED,
            handle_state,
        },
    }
}

impl WmoSceneObjectModelBindingPlan {
    /// Ordered calls for `0x141bd2eb0`: bind `+0x188`, then submit `+0x180`.
    #[must_use]
    pub fn calls(&self) -> [WmoSceneObjectModelBindingCall; 2] {
        [
            WmoSceneObjectModelBindingCall::Bind {
                slot: self.bind_model_slot,
                material_resource: self.bind_material_resource,
                sub_index: self.sub_index,
            },
            WmoSceneObjectModelBindingCall::Submit {
                slot: self.submit_model_slot,
                arg_rdx: self.submit_arg_rdx,
                arg_r8: self.submit_arg_r8,
                descriptor: self.submit_descriptor,
            },
        ]
    }
}

impl WmoSceneObjectModelSubmitPlan {
    /// Sole submit call for `0x141bd2f50`.
    #[must_use]
    pub fn call(&self) -> WmoSceneObjectModelBindingCall {
        WmoSceneObjectModelBindingCall::Submit {
            slot: self.submit_model_slot,
            arg_rdx: self.submit_arg_rdx,
            arg_r8: self.submit_arg_r8,
            descriptor: self.submit_descriptor,
        }
    }
}

/// Resolve qword 0 from a typed model table with 24-byte row stride.
#[must_use]
pub fn pinned_scene_object_model_table_entry(
    table: &WmoSceneObjectModelTable,
    model_index: u8,
) -> Option<u64> {
    table.entry_word(model_index)
}

/// Resolve a raw typed instance/table pair through `0x141bd2eb0`.
///
/// # Errors
///
/// Returns [`WmoSceneObjectModelBindingError`] when the handle, material,
/// or model-table row is missing.
pub fn pinned_scene_object_model_binding_from_instance(
    instance: &WmoSceneObjectModelInstance,
    table: &WmoSceneObjectModelTable,
) -> Result<WmoSceneObjectModelBindingPlan, WmoSceneObjectModelBindingError> {
    let handle = instance
        .handle
        .ok_or(WmoSceneObjectModelBindingError::MissingHandle)?;
    let material = instance
        .material
        .ok_or(WmoSceneObjectModelBindingError::MissingMaterial)?;
    let model_table_entry = pinned_scene_object_model_table_entry(table, instance.model_index)
        .ok_or(WmoSceneObjectModelBindingError::MissingModelTableEntry)?;
    Ok(pinned_scene_object_model_binding(
        instance.model_index,
        instance.sub_index,
        handle.handle,
        handle.state,
        material.resource,
        model_table_entry,
    ))
}

/// Build the submit-only plan for `0x141bd2f50`.
#[must_use]
pub fn pinned_scene_object_model_submit(
    model_index: u8,
    handle: WmoSceneObjectModelHandle,
    model_table_entry: u64,
) -> WmoSceneObjectModelSubmitPlan {
    WmoSceneObjectModelSubmitPlan {
        model_index,
        model_table_index: pinned_scene_object_model_table_index(model_index),
        submit_model_slot: WMO_SCENE_OBJECT_MODEL_SUBMIT_ONLY_SLOT,
        submit_arg_rdx: 0,
        submit_arg_r8: WMO_SCENE_OBJECT_MODEL_SUBMIT_ARG_R8,
        submit_descriptor: WmoSceneObjectModelBindDescriptor {
            handle: handle.handle,
            model_table_entry,
            reserved: WMO_SCENE_OBJECT_MODEL_SUBMIT_RESERVED,
            handle_state: handle.state,
        },
    }
}

/// Resolve a raw typed instance/table pair through `0x141bd2f50`.
///
/// # Errors
///
/// Returns [`WmoSceneObjectModelBindingError`] when the handle or
/// model-table row is missing. The material target is not read on this
/// path.
pub fn pinned_scene_object_model_submit_from_instance(
    instance: &WmoSceneObjectModelInstance,
    table: &WmoSceneObjectModelTable,
) -> Result<WmoSceneObjectModelSubmitPlan, WmoSceneObjectModelBindingError> {
    let handle = instance
        .handle
        .ok_or(WmoSceneObjectModelBindingError::MissingHandle)?;
    let model_table_entry = pinned_scene_object_model_table_entry(table, instance.model_index)
        .ok_or(WmoSceneObjectModelBindingError::MissingModelTableEntry)?;
    Ok(pinned_scene_object_model_submit(
        instance.model_index,
        handle,
        model_table_entry,
    ))
}

/// Pinned model-instance field offsets summarized for callers.
pub const WMO_SCENE_OBJECT_MODEL_BINDING_FIELDS: [(&str, usize); 4] = [
    ("model_index", WMO_MPVD_MODEL_INSTANCE_INDEX_OFFSET),
    ("sub_index", WMO_MPVD_MODEL_INSTANCE_SUB_INDEX_OFFSET),
    ("handle_ptr", WMO_MPVD_MODEL_INSTANCE_HANDLE_PTR_OFFSET),
    ("material_ptr", WMO_MPVD_MODEL_INSTANCE_MATERIAL_PTR_OFFSET),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_plan_matches_pinned_slots_and_descriptor() {
        let plan = pinned_scene_object_model_binding(
            0x12,
            0x34,
            0x1122_3344_5566_7788,
            0x99aa_bbcc,
            0xaabb_ccdd_eeff_0011,
            0x0102_0304_0506_0708,
        );
        assert_eq!(pinned_scene_object_model_table_index(0x12), 0x36);
        assert_eq!(plan.model_index, 0x12);
        assert_eq!(plan.sub_index, 0x34);
        assert_eq!(plan.model_table_index, 0x36);
        assert_eq!(plan.bind_model_slot, 0x188);
        assert_eq!(plan.bind_material_resource, 0xaabb_ccdd_eeff_0011);
        assert_eq!(plan.submit_model_slot, 0x180);
        assert_eq!(plan.submit_arg_rdx, 0);
        assert_eq!(plan.submit_arg_r8, 1);
        assert_eq!(
            plan.submit_descriptor,
            WmoSceneObjectModelBindDescriptor {
                handle: 0x1122_3344_5566_7788,
                model_table_entry: 0x0102_0304_0506_0708,
                reserved: 0,
                handle_state: 0x99aa_bbcc,
            }
        );
        assert_eq!(
            WMO_SCENE_OBJECT_MODEL_BINDING_FIELDS,
            [
                ("model_index", 0x1e0),
                ("sub_index", 0x1e1),
                ("handle_ptr", 0x1b8),
                ("material_ptr", 0x1c0),
            ]
        );
        assert_eq!(WMO_SCENE_OBJECT_MODEL_SUBMIT_DESCRIPTOR_SIZE, 8 + 8 + 4 + 4);
    }

    #[test]
    fn resolves_typed_instance_and_submit_only_paths() {
        let mut entries = vec![WmoSceneObjectModelTableEntry::default(); 7];
        entries[5].qwords = [0x0102_0304_0506_0708, 0xa, 0xb];
        let table = WmoSceneObjectModelTable { entries };
        let instance = WmoSceneObjectModelInstance {
            model_index: 5,
            sub_index: 0x34,
            handle: Some(WmoSceneObjectModelHandle {
                handle: 0x1122_3344_5566_7788,
                state: 0x99aa_bbcc,
            }),
            material: Some(WmoSceneObjectModelMaterial {
                resource: 0xaabb_ccdd_eeff_0011,
            }),
        };
        let plan =
            pinned_scene_object_model_binding_from_instance(&instance, &table).expect("binding");
        assert_eq!(plan.model_table_index, 15);
        assert_eq!(
            plan.submit_descriptor.model_table_entry,
            0x0102_0304_0506_0708
        );
        assert_eq!(plan.bind_material_resource, 0xaabb_ccdd_eeff_0011);
        assert_eq!(
            plan.calls(),
            [
                WmoSceneObjectModelBindingCall::Bind {
                    slot: 0x188,
                    material_resource: 0xaabb_ccdd_eeff_0011,
                    sub_index: 0x34,
                },
                WmoSceneObjectModelBindingCall::Submit {
                    slot: 0x180,
                    arg_rdx: 0,
                    arg_r8: 1,
                    descriptor: plan.submit_descriptor,
                },
            ]
        );
        let submit =
            pinned_scene_object_model_submit_from_instance(&instance, &table).expect("submit only");
        assert_eq!(submit.model_index, 5);
        assert_eq!(submit.model_table_index, 15);
        assert_eq!(submit.submit_model_slot, 0x180);
        assert_eq!(submit.submit_descriptor.handle, 0x1122_3344_5566_7788);
        assert_eq!(submit.submit_descriptor.handle_state, 0x99aa_bbcc);
        assert_eq!(
            submit.call(),
            WmoSceneObjectModelBindingCall::Submit {
                slot: 0x180,
                arg_rdx: 0,
                arg_r8: 1,
                descriptor: submit.submit_descriptor,
            }
        );
        assert_eq!(pinned_scene_object_model_table_entry(&table, 7), None);
        let without_handle = WmoSceneObjectModelInstance {
            handle: None,
            ..instance
        };
        assert_eq!(
            pinned_scene_object_model_binding_from_instance(&without_handle, &table),
            Err(WmoSceneObjectModelBindingError::MissingHandle)
        );
        assert_eq!(
            pinned_scene_object_model_submit_from_instance(&without_handle, &table),
            Err(WmoSceneObjectModelBindingError::MissingHandle)
        );
        let without_material = WmoSceneObjectModelInstance {
            material: None,
            ..instance
        };
        assert_eq!(
            pinned_scene_object_model_binding_from_instance(&without_material, &table),
            Err(WmoSceneObjectModelBindingError::MissingMaterial)
        );
        assert!(pinned_scene_object_model_submit_from_instance(&without_material, &table).is_ok());
        assert_eq!(
            pinned_scene_object_model_binding_from_instance(
                &WmoSceneObjectModelInstance {
                    model_index: 7,
                    ..instance
                },
                &table
            ),
            Err(WmoSceneObjectModelBindingError::MissingModelTableEntry)
        );
    }
}
