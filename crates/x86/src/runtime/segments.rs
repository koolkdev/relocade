//! Descriptor imports, immediately decoded into named architectural values.

use super::Runtime;
use crate::{
    segment::cache::{SegmentCacheValues, SegmentPropertiesValues, SegmentResolutionValues},
    ExceptionValues, ExceptionVector, Segment, SegmentDescriptorInfoValues,
};
use relocade_compiler::{BlockBuilder, BuildError, Func, Program, TypedFunc, Val, I1, I16};

impl Runtime {
    pub(crate) fn import_hosted_descriptors(&mut self, program: &mut Program) {
        self.descriptors = Some(HostedDescriptors::declare(program));
    }
}

#[derive(Clone, Copy)]
pub(crate) struct HostedDescriptors {
    resolve: Func,
    query: TypedFunc<crate::abi::QuerySegmentDescriptorSignature>,
    complete_load: Func,
}

impl HostedDescriptors {
    fn declare(program: &mut Program) -> Self {
        Self {
            resolve: program.import_function(crate::abi::RESOLVE_SEGMENT),
            query: crate::abi::QUERY_SEGMENT_DESCRIPTOR.import(program),
            complete_load: program.import_function(crate::abi::COMPLETE_SEGMENT_LOAD),
        }
    }

    /// Queries the current host descriptor view without loading a segment or
    /// accessing guest memory.
    pub(crate) fn query_segment_descriptor(
        self,
        body: &mut BlockBuilder<'_>,
        selector: &Val<I16>,
    ) -> Result<SegmentDescriptorInfoValues, BuildError> {
        self.query.call(body, selector)
    }

    /// The host reads only canonical table registers and dedicated descriptor
    /// bytes. Other CPU fields need not be published. Resolution does not change
    /// state. A legal but incompatible load stops separately from a segment fault.
    pub(crate) fn resolve_segment(
        self,
        body: &mut BlockBuilder<'_>,
        segment: Segment,
        selector: &Val<I16>,
        on_unsupported: impl Fn(BlockBuilder<'_>) -> Result<(), BuildError>,
        on_fault: impl Fn(BlockBuilder<'_>, ExceptionValues) -> Result<(), BuildError>,
    ) -> Result<SegmentResolutionValues, BuildError> {
        let (
            status,
            error_code,
            base,
            limit,
            selector,
            usable,
            readable,
            writable,
            executable,
            expand_down,
            big,
            needs_completion,
        ) = body.call::<crate::abi::ResolveSegmentResults>(
            self.resolve,
            &[(segment as u32).into(), selector.into()],
        )?;
        body.if_(status.ne(0), |mut fault| {
            let vectors = [
                ExceptionVector::SegmentNotPresent as u32,
                ExceptionVector::StackFault as u32,
                ExceptionVector::GeneralProtection as u32,
                crate::abi::UNSUPPORTED_SEGMENT_LOAD,
            ];
            fault.switch(&status, &vectors, |arm, vector| {
                let error_code = error_code.clone();
                let exception = match vector {
                    Some(vector) if vector == ExceptionVector::SegmentNotPresent as u32 => {
                        ExceptionValues::segment_not_present(error_code)
                    }
                    Some(vector) if vector == ExceptionVector::StackFault as u32 => {
                        ExceptionValues::stack_fault(error_code)
                    }
                    Some(vector) if vector == ExceptionVector::GeneralProtection as u32 => {
                        ExceptionValues::general_protection(error_code)
                    }
                    Some(crate::abi::UNSUPPORTED_SEGMENT_LOAD) => return on_unsupported(arm),
                    _ => return arm.trap(),
                };
                on_fault(arm, exception)
            })?;
            fault.trap()
        })?;
        Ok(SegmentResolutionValues {
            cache: SegmentCacheValues {
                base,
                selector,
                properties: SegmentPropertiesValues {
                    limit,
                    usable,
                    readable,
                    writable,
                    executable,
                    expand_down,
                    big,
                },
            },
            needs_completion,
        })
    }

    pub(crate) fn complete_segment_load(
        self,
        body: &mut BlockBuilder<'_>,
        selector: &Val<I16>,
        needs_completion: Val<I1>,
    ) -> Result<(), BuildError> {
        body.if_(needs_completion, |mut commit| {
            commit.call::<()>(self.complete_load, &[selector.into()])?;
            Ok(())
        })
    }
}
