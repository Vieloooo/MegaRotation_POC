//! Delivery services and independently fed D readers for the G1 Hub.

use super::delivery::{Delivery, DeliveryReader, PreparedBatch, ReaderProgress, record_g};
use super::delivery_source::{CommittedGSource, RowAcceptance};
use super::types::DeliveryEvent;
use batch_services::{
    ServiceConfig,
    accepted_view::{
        CurrentCursor, FinalizedBlock, ReadError, ResumeRequirement, VerifiedDaObject,
    },
    batcher::JobTerminal,
    crypto::SigningKey,
    transaction::LegacyTerms,
};
use l1_adapter::{Config, Reply};
use poc_core::fixture::ValidatedDepFixture;
use poc_types::domain::{DepFixture, ExecutionAnchor, Hash32, L1Position, PublicConfig};
use poc_viewer_gfr::ChainView;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub(crate) enum BatchSourceSide {
    Batcher,
    Certifier,
}

#[derive(Clone, Copy)]
pub(crate) enum DReaderSide {
    A,
    B,
}

pub(crate) struct G1Delivery {
    batcher: CommittedGSource,
    certifier: CommittedGSource,
    delivery: Delivery,
    d_a: DeliveryReader,
    d_b: DeliveryReader,
    run: PathBuf,
}

impl G1Delivery {
    pub(crate) fn open(
        run: &Path,
        public: PublicConfig,
        genesis: ExecutionAnchor,
        dep: DepFixture,
        validated_dep: ValidatedDepFixture,
        service: ServiceConfig,
        driver: &Config,
        l1_genesis: Hash32,
        submitter: SigningKey,
        certifier: SigningKey,
        da: SigningKey,
    ) -> Result<Self, ReadError> {
        let batcher = CommittedGSource::new(public.clone(), genesis.clone(), dep.clone())?;
        let certifier_source = CommittedGSource::new(public.clone(), genesis.clone(), dep)?;
        let delivery = Delivery::open(
            run,
            service,
            "batcher",
            "certifier",
            submitter,
            certifier,
            da,
        )?;
        let d_a = DeliveryReader::open(
            run,
            "d-a",
            public.clone(),
            genesis.clone(),
            validated_dep.clone(),
            driver,
            l1_genesis,
        )?;
        let d_b = DeliveryReader::open(
            run,
            "d-b",
            public,
            genesis,
            validated_dep,
            driver,
            l1_genesis,
        )?;
        Ok(Self {
            batcher,
            certifier: certifier_source,
            delivery,
            d_a,
            d_b,
            run: run.to_path_buf(),
        })
    }

    pub(crate) fn capture(
        &mut self,
        side: BatchSourceSide,
        chain: ChainView<'_>,
        coverage: L1Position,
        resumes: &[ResumeRequirement],
        visible_us: u64,
        rows: &[RowAcceptance],
        next_delivery_id: &mut u64,
    ) -> Result<Vec<DeliveryEvent>, ReadError> {
        match side {
            BatchSourceSide::Batcher => self
                .batcher
                .capture(chain, coverage, resumes, visible_us, rows)?
                .iter()
                .map(|raw| record_g(&self.run, raw, next_delivery_id))
                .collect(),
            BatchSourceSide::Certifier => {
                self.certifier
                    .capture(chain, coverage, resumes, visible_us, rows)?;
                Ok(Vec::new())
            }
        }
    }

    pub(crate) fn reserved_terms(&self) -> Option<LegacyTerms> {
        self.delivery.reserved_terms()
    }

    pub(crate) fn prepare(
        &mut self,
        event_seq: u64,
        tick_us: u64,
        batch_cursor: &CurrentCursor,
        cert_cursor: Option<&CurrentCursor>,
        terms: LegacyTerms,
    ) -> Result<Option<PreparedBatch>, ReadError> {
        self.delivery.prepare(
            event_seq,
            tick_us,
            batch_cursor,
            cert_cursor,
            &self.batcher,
            &self.certifier,
            terms,
        )
    }

    pub(crate) fn observe_inclusion(
        &self,
        reply: &Reply,
        inclusion_us: u64,
        observed_us: u64,
        next_delivery_id: &mut u64,
    ) -> Result<Option<DeliveryEvent>, ReadError> {
        self.delivery
            .observe_inclusion(reply, inclusion_us, observed_us, next_delivery_id)
    }

    pub(crate) fn observe_finality(
        &self,
        reply: &Reply,
        next_delivery_id: &mut u64,
    ) -> Result<Option<DeliveryEvent>, ReadError> {
        self.delivery.observe_finality(reply, next_delivery_id)
    }

    /// The Hub supplies the complete sealed Batcher prefix, starting at genesis.
    pub(crate) fn reconcile(
        &mut self,
        event_seq: u64,
        prefix: &[FinalizedBlock],
    ) -> Result<Option<JobTerminal>, ReadError> {
        self.delivery.reconcile(event_seq, prefix)
    }

    pub(crate) fn retrieve_da(
        &mut self,
        event_seq: u64,
        commitment: Hash32,
    ) -> Result<VerifiedDaObject, ReadError> {
        self.delivery.retrieve_da(event_seq, commitment)
    }

    pub(crate) fn set_batcher_available(&mut self, available: bool) {
        self.delivery.set_batcher_available(available);
    }

    pub(crate) fn set_certifier_available(&mut self, available: bool) {
        self.delivery.set_certifier_available(available);
    }

    pub(crate) fn set_da_available(&mut self, available: bool) {
        self.delivery.set_da_available(available);
    }

    pub(crate) fn receive_block(
        &mut self,
        side: DReaderSide,
        block: &FinalizedBlock,
        visible_us: u64,
        next_delivery_id: &mut u64,
    ) -> Result<Vec<DeliveryEvent>, ReadError> {
        self.reader_mut(side)
            .receive_block(block, visible_us, next_delivery_id)
    }

    pub(crate) fn offer_da(
        &mut self,
        side: DReaderSide,
        position: L1Position,
        bytes: &[u8],
        tick_us: u64,
        next_delivery_id: &mut u64,
    ) -> Result<DeliveryEvent, ReadError> {
        self.reader_mut(side)
            .offer_da(position, bytes, tick_us, next_delivery_id)
    }

    pub(crate) fn step(
        &mut self,
        side: DReaderSide,
        tick_us: u64,
        next_delivery_id: &mut u64,
    ) -> Result<ReaderProgress, ReadError> {
        self.reader_mut(side).step(tick_us, next_delivery_id)
    }

    pub(crate) fn head(&self, side: DReaderSide) -> Option<ExecutionAnchor> {
        match side {
            DReaderSide::A => self.d_a.head(),
            DReaderSide::B => self.d_b.head(),
        }
    }

    fn reader_mut(&mut self, side: DReaderSide) -> &mut DeliveryReader {
        match side {
            DReaderSide::A => &mut self.d_a,
            DReaderSide::B => &mut self.d_b,
        }
    }
}
