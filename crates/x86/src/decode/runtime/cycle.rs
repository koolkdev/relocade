//! Shared continuation for the ordinary direct opcode path.

use relocade_compiler::{BlockBuilder, BuildError, Val, I1, I32, I8};

use crate::{
    instruction::{DecodedInstruction, OpcodeMap, PrefixState},
    memory::{PageCache, PageCacheInputs},
};

use super::{
    cursor::{RuntimeCursor, DIRECT_FETCH_BYTES},
    DecodeContinuation, DecodeState, InstructionDecoder, RuntimeDecoder,
};

impl RuntimeDecoder {
    pub(super) fn decode_cycle(
        &self,
        mut body: BlockBuilder<'_>,
        cursor: RuntimeCursor<'_>,
        opcode: &Val<I8>,
        code_default_is_32_bit: &Val<I1>,
        before_instruction: &impl Fn(&mut BlockBuilder<'_>, &Val<I32>, bool) -> Result<(), BuildError>,
        complete_instruction: &impl Fn(
            BlockBuilder<'_>,
            DecodedInstruction<Val<I32>, Val<I32>>,
            &DecodeContinuation,
        ) -> Result<(), BuildError>,
    ) -> Result<(), BuildError> {
        // CS loads dispatch, so ordinary loop iterations retain the entry default.
        let fetch = cursor.fetch.clone();
        let initial = (
            cursor.instruction_eip(),
            opcode,
            cursor.physical_start().expect("direct opcode entry"),
            PageCache::EMPTY,
        );
        body.loop_::<(I32, I8, I32, PageCacheInputs), ()>(
            initial,
            |mut iteration, labels, (start, opcode, physical, cache)| {
                let mut fetch = fetch.clone();
                let mut cache = PageCache::from_inputs(cache);
                iteration.block::<()>(|body, next| {
                    let cursor =
                        RuntimeCursor::new(&body, fetch.clone(), &start, Some(&physical), 1)?;
                    let continuation = DecodeContinuation::Cycle(next);
                    InstructionDecoder {
                        decoder: self,
                        code_default_is_32_bit: code_default_is_32_bit.clone(),
                        complete_instruction: |body: BlockBuilder<'_>, instruction| {
                            complete_instruction(body, instruction, &continuation)
                        },
                        memory_continuation: None,
                    }
                    .decode_direct(body, cursor, &opcode)
                })?;
                // Each completed instruction publishes before this shared fetch.
                // A helper transfer leaves the activation and discards its cache.
                let start = fetch.eip(&mut iteration)?;
                before_instruction(&mut iteration, &start, true)?;
                let direct = fetch.probe_window(
                    &mut iteration,
                    &start,
                    DIRECT_FETCH_BYTES,
                    Some(&mut cache),
                )?;
                iteration.if_(&direct.unavailable, |fallback| {
                    // The instruction boundary has already been checked.
                    Self::resume(fallback, self.exact)
                })?;
                let mut cursor = RuntimeCursor::new(
                    &iteration,
                    fetch.clone(),
                    &start,
                    Some(&direct.physical),
                    0,
                )?;
                let opcode = cursor.byte(&mut iteration)?;
                iteration.branch(
                    &labels.again,
                    (start, opcode, direct.physical, cache.into_inputs()),
                )
            },
        )?;
        body.trap()
    }
}

impl<C> InstructionDecoder<'_, C>
where
    C: Fn(BlockBuilder<'_>, DecodedInstruction<Val<I32>, Val<I32>>) -> Result<(), BuildError>,
{
    /// Memory forms share their address decoder within the same iteration.
    /// Register forms complete through the enclosing instruction continuation.
    fn decode_direct(
        &self,
        mut body: BlockBuilder<'_>,
        cursor: RuntimeCursor<'_>,
        opcode: &Val<I8>,
    ) -> Result<(), BuildError> {
        let prefixes = PrefixState::default();
        let (extended, form_index, modrm) = body.block::<(I1, I32, I8)>(|body, memory| {
            InstructionDecoder {
                decoder: self.decoder,
                code_default_is_32_bit: self.code_default_is_32_bit.clone(),
                complete_instruction: &self.complete_instruction,
                memory_continuation: Some(memory),
            }
            .decode_opcode(
                body,
                cursor.clone(),
                DecodeState {
                    prefixes: prefixes.clone(),
                    ..DecodeState::default()
                },
                opcode,
            )
        })?;
        let decode_memory = |body: BlockBuilder<'_>, map| {
            let cursor = RuntimeCursor::new(
                &body,
                cursor.fetch.clone(),
                cursor.instruction_eip(),
                cursor.physical_start(),
                super::handlers::DecodePoint::MemoryOperand(map).consumed(),
            )?;
            self.decode_memory_operands(
                body,
                cursor,
                DecodeState {
                    prefixes: prefixes.clone(),
                    map,
                },
                &form_index,
                &modrm,
            )
        };
        body.if_else(
            extended,
            |body| decode_memory(body, OpcodeMap::Extended),
            |body| decode_memory(body, OpcodeMap::Primary),
        )?;
        body.trap()
    }
}
