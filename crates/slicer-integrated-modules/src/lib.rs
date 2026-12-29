use slicer_scheduler::IntegratedModuleRegistration;
use slicer_sdk::native::NativeStageEntry;

#[cfg(feature = "alignedrectilinear-infill")]
use alignedrectilinear_infill::AlignedRectilinearInfill;
#[cfg(feature = "archimedean-chords-infill")]
use archimedean_chords_infill::ArchimedeanChordsInfill;
#[cfg(feature = "billow-fuzzy-skin")]
use billow_fuzzy_skin::BillowFuzzySkin;
#[cfg(feature = "concentric-infill")]
use concentric_infill::ConcentricInfill;
#[cfg(feature = "conical-overhang")]
use conical_overhang::ConicalOverhangModule;
#[cfg(feature = "crosshatch-infill")]
use crosshatch_infill::CrossHatchInfill;
#[cfg(feature = "fan-mover")]
use fan_mover::FanMover;
#[cfg(feature = "fuzzy-skin")]
use fuzzy_skin::FuzzySkinModule;
#[cfg(feature = "gyroid-infill")]
use gyroid_infill::GyroidInfill;
#[cfg(feature = "hilbert-curve-infill")]
use hilbert_curve_infill::HilbertCurveInfill;
#[cfg(feature = "infill-gap-fill")]
use infill_gap_fill::InfillGapFill;
#[cfg(feature = "infill-linker")]
use infill_linker::InfillLinker;
#[cfg(feature = "interlocking-beams")]
use interlocking_beams::InterlockingBeams;
#[cfg(feature = "lateral-honeycomb-infill")]
use lateral_honeycomb_infill::LateralHoneycombInfill;
#[cfg(feature = "lateral-lattice-infill")]
use lateral_lattice_infill::LateralLatticeInfill;
#[cfg(feature = "layer-planner-default")]
use layer_planner_default::DefaultLayerPlanner;
#[cfg(feature = "lightning-infill")]
use lightning_infill::LightningInfill;
#[cfg(feature = "locked-zag-infill")]
use locked_zag_infill::LockedZagInfill;
#[cfg(feature = "machine-gcode-emit")]
use machine_gcode_emit::MachineGcodeEmit;
#[cfg(feature = "monotonic-infill")]
use monotonic_infill::MonotonicInfill;
#[cfg(feature = "monotonicline-infill")]
use monotonicline_infill::MonotoniclineInfill;
#[cfg(feature = "octagram-spiral-infill")]
use octagram_spiral_infill::OctagramSpiralInfill;
#[cfg(feature = "overhang-classifier-default")]
use overhang_classifier_default::OverhangClassifierDefault;
#[cfg(feature = "part-cooling")]
use part_cooling::PartCooling;
#[cfg(feature = "path-optimization-default")]
use path_optimization_default::PathOptimizationDefault;
#[cfg(feature = "perlin-fuzzy-skin")]
use perlin_fuzzy_skin::PerlinFuzzySkin;
#[cfg(feature = "polyhole")]
use polyhole::PolyholeModule;
#[cfg(feature = "pressure-equalizer")]
use pressure_equalizer::PressureEqualizer;
#[cfg(feature = "print-validator")]
use print_validator::PrintValidator;
#[cfg(feature = "rectilinear-infill")]
use rectilinear_infill::RectilinearInfill;
#[cfg(feature = "ridged-multi-fuzzy-skin")]
use ridged_multi_fuzzy_skin::RidgedMultiFuzzySkin;
#[cfg(feature = "ripple-fuzzy-skin")]
use ripple_fuzzy_skin::RippleFuzzySkin;
#[cfg(feature = "seam-placer")]
use seam_placer::SeamPlacer;
#[cfg(feature = "seam-planner-default")]
use seam_planner_default::SeamPlannerDefault;
#[cfg(feature = "skirt-brim")]
use skirt_brim::SkirtBrim;
#[cfg(feature = "slice-compensation")]
use slice_compensation::SliceCompensationModule;
#[cfg(feature = "support-linker")]
use support_linker::SupportLinker;
#[cfg(feature = "support-surface-ironing")]
use support_surface_ironing::SupportSurfaceIroning;
#[cfg(feature = "top-surface-ironing")]
use top_surface_ironing::TopSurfaceIroning;
#[cfg(feature = "traditional-support")]
use traditional_support::TraditionalSupport;
#[cfg(feature = "traditional-support-body")]
use traditional_support_body::TraditionalSupportBody;
#[cfg(feature = "traditional-support-body-grid")]
use traditional_support_body_grid::GridSupportBody;
#[cfg(feature = "traditional-support-body-honeycomb")]
use traditional_support_body_honeycomb::TraditionalSupportBodyHoneycomb;
#[cfg(feature = "traditional-support-interface-grid")]
use traditional_support_interface_grid::TraditionalSupportInterfaceGrid;
#[cfg(feature = "tree-support")]
use tree_support::TreeSupport;
#[cfg(feature = "voronoi-fuzzy-skin")]
use voronoi_fuzzy_skin::VoronoiFuzzySkin;
#[cfg(feature = "wave-overhangs")]
use wave_overhangs::WaveOverhangs;
#[cfg(feature = "wipe-tower")]
use wipe_tower::WipeTower;
#[cfg(feature = "z-anti-aliasing")]
use z_anti_aliasing::ZAntiAliasing;

#[cfg(feature = "raft-default")]
use raft_default::RaftDefault;

#[cfg(feature = "arachne-perimeters")]
use arachne_perimeters::ArachnePerimeters;
#[cfg(feature = "classic-perimeters")]
use classic_perimeters::ClassicPerimeters;
#[cfg(feature = "traditional-support-planner")]
use traditional_support_planner::SupportPlanner as TraditionalSupportPlanner;
#[cfg(feature = "tree-support-planner")]
use tree_support_planner::SupportPlanner as TreeSupportPlanner;

#[cfg(feature = "classic-perimeters")]
const CLASSIC_PERIMETERS_MANIFEST: &str =
    include_str!("../../../modules/core-modules/classic-perimeters/classic-perimeters.toml");
#[cfg(feature = "arachne-perimeters")]
const ARACHNE_PERIMETERS_MANIFEST: &str =
    include_str!("../../../modules/core-modules/arachne-perimeters/arachne-perimeters.toml");
#[cfg(feature = "tree-support-planner")]
const TREE_SUPPORT_PLANNER_MANIFEST: &str =
    include_str!("../../../modules/core-modules/tree-support-planner/tree-support-planner.toml");
#[cfg(feature = "traditional-support-planner")]
const TRADITIONAL_SUPPORT_PLANNER_MANIFEST: &str = include_str!(
    "../../../modules/core-modules/traditional-support-planner/traditional-support-planner.toml"
);
macro_rules! manifest_const {
    ($name:ident, $feature:literal, $path:literal) => {
        #[cfg(feature = $feature)]
        const $name: &str = include_str!($path);
    };
}
manifest_const!(
    FUZZY_SKIN_MANIFEST,
    "fuzzy-skin",
    "../../../modules/core-modules/fuzzy-skin/fuzzy-skin.toml"
);
manifest_const!(
    PERLIN_FUZZY_SKIN_MANIFEST,
    "perlin-fuzzy-skin",
    "../../../modules/core-modules/perlin-fuzzy-skin/perlin-fuzzy-skin.toml"
);
manifest_const!(
    BILLOW_FUZZY_SKIN_MANIFEST,
    "billow-fuzzy-skin",
    "../../../modules/core-modules/billow-fuzzy-skin/billow-fuzzy-skin.toml"
);
manifest_const!(
    RIDGED_MULTI_FUZZY_SKIN_MANIFEST,
    "ridged-multi-fuzzy-skin",
    "../../../modules/core-modules/ridged-multi-fuzzy-skin/ridged-multi-fuzzy-skin.toml"
);
manifest_const!(
    VORONOI_FUZZY_SKIN_MANIFEST,
    "voronoi-fuzzy-skin",
    "../../../modules/core-modules/voronoi-fuzzy-skin/voronoi-fuzzy-skin.toml"
);
manifest_const!(
    RIPPLE_FUZZY_SKIN_MANIFEST,
    "ripple-fuzzy-skin",
    "../../../modules/core-modules/ripple-fuzzy-skin/ripple-fuzzy-skin.toml"
);
manifest_const!(
    GYROID_INFILL_MANIFEST,
    "gyroid-infill",
    "../../../modules/core-modules/gyroid-infill/gyroid-infill.toml"
);
manifest_const!(
    CROSSHATCH_INFILL_MANIFEST,
    "crosshatch-infill",
    "../../../modules/core-modules/crosshatch-infill/crosshatch-infill.toml"
);
manifest_const!(
    MONOTONIC_INFILL_MANIFEST,
    "monotonic-infill",
    "../../../modules/core-modules/monotonic-infill/monotonic-infill.toml"
);
manifest_const!(
    MONOTONICLINEINFILL_MANIFEST,
    "monotonicline-infill",
    "../../../modules/core-modules/monotonicline-infill/monotonicline-infill.toml"
);
manifest_const!(
    ALIGNEDRECTILINEARINFILL_MANIFEST,
    "alignedrectilinear-infill",
    "../../../modules/core-modules/alignedrectilinear-infill/alignedrectilinear-infill.toml"
);
manifest_const!(
    CONCENTRICINFILL_MANIFEST,
    "concentric-infill",
    "../../../modules/core-modules/concentric-infill/concentric-infill.toml"
);
manifest_const!(
    HILBERTCURVEINFILL_MANIFEST,
    "hilbert-curve-infill",
    "../../../modules/core-modules/hilbert-curve-infill/hilbert-curve-infill.toml"
);
manifest_const!(
    ARCHIMEDEANCHORDSINFILL_MANIFEST,
    "archimedean-chords-infill",
    "../../../modules/core-modules/archimedean-chords-infill/archimedean-chords-infill.toml"
);
manifest_const!(
    OCTAGRAMSPIRALINFILL_MANIFEST,
    "octagram-spiral-infill",
    "../../../modules/core-modules/octagram-spiral-infill/octagram-spiral-infill.toml"
);
manifest_const!(
    LATERAL_LATTICE_INFILL_MANIFEST,
    "lateral-lattice-infill",
    "../../../modules/core-modules/lateral-lattice-infill/lateral-lattice-infill.toml"
);
manifest_const!(
    LATERAL_HONEYCOMB_INFILL_MANIFEST,
    "lateral-honeycomb-infill",
    "../../../modules/core-modules/lateral-honeycomb-infill/lateral-honeycomb-infill.toml"
);
manifest_const!(
    LOCKED_ZAG_INFILL_MANIFEST,
    "locked-zag-infill",
    "../../../modules/core-modules/locked-zag-infill/locked-zag-infill.toml"
);
manifest_const!(
    INFILL_LINKER_MANIFEST,
    "infill-linker",
    "../../../modules/core-modules/infill-linker/infill-linker.toml"
);
manifest_const!(
    INFILL_GAP_FILL_MANIFEST,
    "infill-gap-fill",
    "../../../modules/core-modules/infill-gap-fill/infill-gap-fill.toml"
);
manifest_const!(
    LAYER_PLANNER_DEFAULT_MANIFEST,
    "layer-planner-default",
    "../../../modules/core-modules/layer-planner-default/layer-planner-default.toml"
);
manifest_const!(
    LIGHTNING_INFILL_MANIFEST,
    "lightning-infill",
    "../../../modules/core-modules/lightning-infill/lightning-infill.toml"
);
manifest_const!(
    OVERHANG_CLASSIFIER_DEFAULT_MANIFEST,
    "overhang-classifier-default",
    "../../../modules/core-modules/overhang-classifier-default/overhang-classifier-default.toml"
);
manifest_const!(
    PART_COOLING_MANIFEST,
    "part-cooling",
    "../../../modules/core-modules/part-cooling/part-cooling.toml"
);
manifest_const!(
    FAN_MOVER_MANIFEST,
    "fan-mover",
    "../../../modules/core-modules/fan-mover/fan-mover.toml"
);
manifest_const!(
    RECTILINEAR_INFILL_MANIFEST,
    "rectilinear-infill",
    "../../../modules/core-modules/rectilinear-infill/rectilinear-infill.toml"
);
manifest_const!(
    SEAM_PLACER_MANIFEST,
    "seam-placer",
    "../../../modules/core-modules/seam-placer/seam-placer.toml"
);
manifest_const!(
    SEAM_PLANNER_DEFAULT_MANIFEST,
    "seam-planner-default",
    "../../../modules/core-modules/seam-planner-default/seam-planner-default.toml"
);
manifest_const!(
    SKIRT_BRIM_MANIFEST,
    "skirt-brim",
    "../../../modules/core-modules/skirt-brim/skirt-brim.toml"
);
manifest_const!(
    SUPPORT_LINKER_MANIFEST,
    "support-linker",
    "../../../modules/core-modules/support-linker/support-linker.toml"
);
manifest_const!(
    SUPPORT_SURFACE_IRONING_MANIFEST,
    "support-surface-ironing",
    "../../../modules/core-modules/support-surface-ironing/support-surface-ironing.toml"
);
manifest_const!(
    TOP_SURFACE_IRONING_MANIFEST,
    "top-surface-ironing",
    "../../../modules/core-modules/top-surface-ironing/top-surface-ironing.toml"
);
manifest_const!(
    TRADITIONAL_SUPPORT_MANIFEST,
    "traditional-support",
    "../../../modules/core-modules/traditional-support/traditional-support.toml"
);
manifest_const!(
    TRADITIONAL_SUPPORT_BODY_MANIFEST,
    "traditional-support-body",
    "../../../modules/core-modules/traditional-support-body/traditional-support-body.toml"
);
manifest_const!(
    TRADITIONAL_SUPPORT_BODY_HONEYCOMB_MANIFEST,
    "traditional-support-body-honeycomb",
    "../../../modules/core-modules/traditional-support-body-honeycomb/traditional-support-body-honeycomb.toml"
);
manifest_const!(
    TRADITIONAL_SUPPORT_BODY_GRID_MANIFEST,
    "traditional-support-body-grid",
    "../../../modules/core-modules/traditional-support-body-grid/traditional-support-body-grid.toml"
);
manifest_const!(
    TRADITIONAL_SUPPORT_INTERFACE_GRID_MANIFEST,
    "traditional-support-interface-grid",
    "../../../modules/core-modules/traditional-support-interface-grid/traditional-support-interface-grid.toml"
);
manifest_const!(
    TREE_SUPPORT_MANIFEST,
    "tree-support",
    "../../../modules/core-modules/tree-support/tree-support.toml"
);
manifest_const!(
    WIPE_TOWER_MANIFEST,
    "wipe-tower",
    "../../../modules/core-modules/wipe-tower/wipe-tower.toml"
);
manifest_const!(
    PATH_OPTIMIZATION_DEFAULT_MANIFEST,
    "path-optimization-default",
    "../../../modules/core-modules/path-optimization-default/path-optimization-default.toml"
);
manifest_const!(
    MACHINE_GCODE_EMIT_MANIFEST,
    "machine-gcode-emit",
    "../../../modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml"
);
manifest_const!(
    PRESSURE_EQUALIZER_MANIFEST,
    "pressure-equalizer",
    "../../../modules/core-modules/pressure-equalizer/pressure-equalizer.toml"
);
manifest_const!(
    WAVE_OVERHANGS_MANIFEST,
    "wave-overhangs",
    "../../../modules/core-modules/wave-overhangs/wave-overhangs.toml"
);
manifest_const!(
    CONICAL_OVERHANG_MANIFEST,
    "conical-overhang",
    "../../../modules/core-modules/conical-overhang/conical-overhang.toml"
);
manifest_const!(
    SLICE_COMPENSATION_MANIFEST,
    "slice-compensation",
    "../../../modules/core-modules/slice-compensation/slice-compensation.toml"
);
manifest_const!(
    INTERLOCKING_BEAMS_MANIFEST,
    "interlocking-beams",
    "../../../modules/core-modules/interlocking-beams/interlocking-beams.toml"
);
manifest_const!(
    POLYHOLE_MANIFEST,
    "polyhole",
    "../../../modules/core-modules/polyhole/polyhole.toml"
);
manifest_const!(
    PRINT_VALIDATOR_MANIFEST,
    "print-validator",
    "../../../modules/core-modules/print-validator/print-validator.toml"
);
manifest_const!(
    RAFT_DEFAULT_MANIFEST,
    "raft-default",
    "../../../modules/core-modules/raft-default/raft-default.toml"
);
manifest_const!(
    Z_ANTI_ALIASING_MANIFEST,
    "z-anti-aliasing",
    "../../../modules/core-modules/z-anti-aliasing/z-anti-aliasing.toml"
);

macro_rules! integrated_registry {
    ($(($feature:literal, $manifest:ident, $module:ty, $id:literal, $origin:literal)),+ $(,)?) => {
        /// Return the integrated module manifests enabled for this build.
        pub fn integrated_registrations() -> Vec<IntegratedModuleRegistration> {
            vec![$(
                {
                    #[cfg(feature = $feature)]
                    {
                        Some(IntegratedModuleRegistration {
                        manifest_toml: $manifest,
                        origin_label: $origin,
                        })
                    }
                    #[cfg(not(feature = $feature))]
                    {
                        None
                    }
                }
            ),+]
            .into_iter()
            .flatten()
            .collect()
        }

        /// Return native entry points for the integrated modules enabled for this build.
        pub fn native_entries() -> Vec<(String, NativeStageEntry)> {
            vec![$(
                {
                    #[cfg(feature = $feature)]
                    {
                        Some((String::from($id), <$module>::__slicer_native_entry()))
                    }
                    #[cfg(not(feature = $feature))]
                    {
                        None
                    }
                }
            ),+]
            .into_iter()
            .flatten()
            .collect()
        }
    };
}

integrated_registry!(
    (
        "classic-perimeters",
        CLASSIC_PERIMETERS_MANIFEST,
        ClassicPerimeters,
        "com.core.classic-perimeters",
        "integrated://classic-perimeters"
    ),
    (
        "arachne-perimeters",
        ARACHNE_PERIMETERS_MANIFEST,
        ArachnePerimeters,
        "com.core.arachne-perimeters",
        "integrated://arachne-perimeters"
    ),
    (
        "tree-support-planner",
        TREE_SUPPORT_PLANNER_MANIFEST,
        TreeSupportPlanner,
        "com.core.tree-support-planner",
        "integrated://tree-support-planner"
    ),
    (
        "traditional-support-planner",
        TRADITIONAL_SUPPORT_PLANNER_MANIFEST,
        TraditionalSupportPlanner,
        "com.core.traditional-support-planner",
        "integrated://traditional-support-planner"
    ),
    (
        "fuzzy-skin",
        FUZZY_SKIN_MANIFEST,
        FuzzySkinModule,
        "com.core.fuzzy-skin",
        "integrated://fuzzy-skin"
    ),
    (
        "perlin-fuzzy-skin",
        PERLIN_FUZZY_SKIN_MANIFEST,
        PerlinFuzzySkin,
        "com.core.perlin-fuzzy-skin",
        "integrated://perlin-fuzzy-skin"
    ),
    (
        "billow-fuzzy-skin",
        BILLOW_FUZZY_SKIN_MANIFEST,
        BillowFuzzySkin,
        "com.core.billow-fuzzy-skin",
        "integrated://billow-fuzzy-skin"
    ),
    (
        "ridged-multi-fuzzy-skin",
        RIDGED_MULTI_FUZZY_SKIN_MANIFEST,
        RidgedMultiFuzzySkin,
        "com.core.ridged-multi-fuzzy-skin",
        "integrated://ridged-multi-fuzzy-skin"
    ),
    (
        "voronoi-fuzzy-skin",
        VORONOI_FUZZY_SKIN_MANIFEST,
        VoronoiFuzzySkin,
        "com.core.voronoi-fuzzy-skin",
        "integrated://voronoi-fuzzy-skin"
    ),
    (
        "ripple-fuzzy-skin",
        RIPPLE_FUZZY_SKIN_MANIFEST,
        RippleFuzzySkin,
        "com.core.ripple-fuzzy-skin",
        "integrated://ripple-fuzzy-skin"
    ),
    (
        "gyroid-infill",
        GYROID_INFILL_MANIFEST,
        GyroidInfill,
        "com.core.gyroid-infill",
        "integrated://gyroid-infill"
    ),
    (
        "crosshatch-infill",
        CROSSHATCH_INFILL_MANIFEST,
        CrossHatchInfill,
        "com.core.crosshatch-infill",
        "integrated://crosshatch-infill"
    ),
    (
        "monotonic-infill",
        MONOTONIC_INFILL_MANIFEST,
        MonotonicInfill,
        "com.core.monotonic-infill",
        "integrated://monotonic-infill"
    ),
    (
        "monotonicline-infill",
        MONOTONICLINEINFILL_MANIFEST,
        MonotoniclineInfill,
        "com.core.monotonicline-infill",
        "integrated://monotonicline-infill"
    ),
    (
        "alignedrectilinear-infill",
        ALIGNEDRECTILINEARINFILL_MANIFEST,
        AlignedRectilinearInfill,
        "com.core.alignedrectilinear-infill",
        "integrated://alignedrectilinear-infill"
    ),
    (
        "concentric-infill",
        CONCENTRICINFILL_MANIFEST,
        ConcentricInfill,
        "com.core.concentric-infill",
        "integrated://concentric-infill"
    ),
    (
        "hilbert-curve-infill",
        HILBERTCURVEINFILL_MANIFEST,
        HilbertCurveInfill,
        "com.core.hilbert-curve-infill",
        "integrated://hilbert-curve-infill"
    ),
    (
        "archimedean-chords-infill",
        ARCHIMEDEANCHORDSINFILL_MANIFEST,
        ArchimedeanChordsInfill,
        "com.core.archimedean-chords-infill",
        "integrated://archimedean-chords-infill"
    ),
    (
        "octagram-spiral-infill",
        OCTAGRAMSPIRALINFILL_MANIFEST,
        OctagramSpiralInfill,
        "com.core.octagram-spiral-infill",
        "integrated://octagram-spiral-infill"
    ),
    (
        "lateral-lattice-infill",
        LATERAL_LATTICE_INFILL_MANIFEST,
        LateralLatticeInfill,
        "com.core.lateral-lattice-infill",
        "integrated://lateral-lattice-infill"
    ),
    (
        "lateral-honeycomb-infill",
        LATERAL_HONEYCOMB_INFILL_MANIFEST,
        LateralHoneycombInfill,
        "com.core.lateral-honeycomb-infill",
        "integrated://lateral-honeycomb-infill"
    ),
    (
        "locked-zag-infill",
        LOCKED_ZAG_INFILL_MANIFEST,
        LockedZagInfill,
        "com.core.locked-zag-infill",
        "integrated://locked-zag-infill"
    ),
    (
        "infill-linker",
        INFILL_LINKER_MANIFEST,
        InfillLinker,
        "com.core.infill-linker",
        "integrated://infill-linker"
    ),
    (
        "infill-gap-fill",
        INFILL_GAP_FILL_MANIFEST,
        InfillGapFill,
        "com.core.infill-gap-fill",
        "integrated://infill-gap-fill"
    ),
    (
        "layer-planner-default",
        LAYER_PLANNER_DEFAULT_MANIFEST,
        DefaultLayerPlanner,
        "com.core.layer-planner-default",
        "integrated://layer-planner-default"
    ),
    (
        "lightning-infill",
        LIGHTNING_INFILL_MANIFEST,
        LightningInfill,
        "com.core.lightning-infill",
        "integrated://lightning-infill"
    ),
    (
        "overhang-classifier-default",
        OVERHANG_CLASSIFIER_DEFAULT_MANIFEST,
        OverhangClassifierDefault,
        "com.core.overhang-classifier-default",
        "integrated://overhang-classifier-default"
    ),
    (
        "part-cooling",
        PART_COOLING_MANIFEST,
        PartCooling,
        "com.core.part-cooling",
        "integrated://part-cooling"
    ),
    (
        "rectilinear-infill",
        RECTILINEAR_INFILL_MANIFEST,
        RectilinearInfill,
        "com.core.rectilinear-infill",
        "integrated://rectilinear-infill"
    ),
    (
        "wave-overhangs",
        WAVE_OVERHANGS_MANIFEST,
        WaveOverhangs,
        "com.core.wave-overhangs",
        "integrated://wave-overhangs"
    ),
    (
        "seam-placer",
        SEAM_PLACER_MANIFEST,
        SeamPlacer,
        "com.core.seam-placer",
        "integrated://seam-placer"
    ),
    (
        "seam-planner-default",
        SEAM_PLANNER_DEFAULT_MANIFEST,
        SeamPlannerDefault,
        "com.core.seam-planner-default",
        "integrated://seam-planner-default"
    ),
    (
        "skirt-brim",
        SKIRT_BRIM_MANIFEST,
        SkirtBrim,
        "com.core.skirt-brim",
        "integrated://skirt-brim"
    ),
    (
        "support-surface-ironing",
        SUPPORT_SURFACE_IRONING_MANIFEST,
        SupportSurfaceIroning,
        "com.core.support-surface-ironing",
        "integrated://support-surface-ironing"
    ),
    (
        "top-surface-ironing",
        TOP_SURFACE_IRONING_MANIFEST,
        TopSurfaceIroning,
        "com.core.top-surface-ironing",
        "integrated://top-surface-ironing"
    ),
    (
        "traditional-support",
        TRADITIONAL_SUPPORT_MANIFEST,
        TraditionalSupport,
        "com.core.traditional-support",
        "integrated://traditional-support"
    ),
    (
        "tree-support",
        TREE_SUPPORT_MANIFEST,
        TreeSupport,
        "com.core.tree-support",
        "integrated://tree-support"
    ),
    (
        "wipe-tower",
        WIPE_TOWER_MANIFEST,
        WipeTower,
        "com.core.wipe-tower",
        "integrated://wipe-tower"
    ),
    (
        "path-optimization-default",
        PATH_OPTIMIZATION_DEFAULT_MANIFEST,
        PathOptimizationDefault,
        "com.core.path-optimization-default",
        "integrated://path-optimization-default"
    ),
    (
        "machine-gcode-emit",
        MACHINE_GCODE_EMIT_MANIFEST,
        MachineGcodeEmit,
        "com.core.machine-gcode-emit",
        "integrated://machine-gcode-emit"
    ),
    (
        "pressure-equalizer",
        PRESSURE_EQUALIZER_MANIFEST,
        PressureEqualizer,
        "com.core.pressure-equalizer",
        "integrated://pressure-equalizer"
    ),
    (
        "raft-default",
        RAFT_DEFAULT_MANIFEST,
        RaftDefault,
        "com.core.raft-default",
        "integrated://raft-default"
    ),
    (
        "support-linker",
        SUPPORT_LINKER_MANIFEST,
        SupportLinker,
        "com.core.support-linker",
        "integrated://support-linker"
    ),
    (
        "traditional-support-body",
        TRADITIONAL_SUPPORT_BODY_MANIFEST,
        TraditionalSupportBody,
        "com.core.traditional-support-body",
        "integrated://traditional-support-body"
    ),
    (
        "traditional-support-body-honeycomb",
        TRADITIONAL_SUPPORT_BODY_HONEYCOMB_MANIFEST,
        TraditionalSupportBodyHoneycomb,
        "com.core.traditional-support-body-honeycomb",
        "integrated://traditional-support-body-honeycomb"
    ),
    (
        "traditional-support-body-grid",
        TRADITIONAL_SUPPORT_BODY_GRID_MANIFEST,
        GridSupportBody,
        "com.core.traditional-support-body-grid",
        "integrated://traditional-support-body-grid"
    ),
    (
        "fan-mover",
        FAN_MOVER_MANIFEST,
        FanMover,
        "com.core.fan-mover",
        "integrated://fan-mover"
    ),
    (
        "traditional-support-interface-grid",
        TRADITIONAL_SUPPORT_INTERFACE_GRID_MANIFEST,
        TraditionalSupportInterfaceGrid,
        "com.core.traditional-support-interface-grid",
        "integrated://traditional-support-interface-grid"
    ),
    (
        "z-anti-aliasing",
        Z_ANTI_ALIASING_MANIFEST,
        ZAntiAliasing,
        "com.core.z-anti-aliasing",
        "integrated://z-anti-aliasing"
    ),
    (
        "conical-overhang",
        CONICAL_OVERHANG_MANIFEST,
        ConicalOverhangModule,
        "com.core.conical-overhang",
        "integrated://conical-overhang"
    ),
    (
        "slice-compensation",
        SLICE_COMPENSATION_MANIFEST,
        SliceCompensationModule,
        "com.core.slice-compensation",
        "integrated://slice-compensation"
    ),
    (
        "polyhole",
        POLYHOLE_MANIFEST,
        PolyholeModule,
        "com.core.polyhole",
        "integrated://polyhole"
    ),
    (
        "interlocking-beams",
        INTERLOCKING_BEAMS_MANIFEST,
        InterlockingBeams,
        "com.core.interlocking-beams",
        "integrated://interlocking-beams"
    ),
    (
        "print-validator",
        PRINT_VALIDATOR_MANIFEST,
        PrintValidator,
        "com.core.print-validator",
        "integrated://print-validator"
    ),
);

/// Return the generated prepared pair for every integrated module that declares
/// the preparation capability.
///
/// A module joins by declaring `[preparation]` in its manifest **and** adding a
/// row here; the accessor itself does not change. The table is code-side because
/// the generated `__slicer_prepared_native_entry()` /
/// `__SLICER_PREPARATION_SCHEMA` pair is a typed associated item, not something
/// discoverable from a manifest string at runtime.
#[cfg(not(feature = "wasm-guest"))]
pub fn prepared_native_entries() -> Vec<(
    String,
    slicer_sdk::native::NativePreparedStageEntry,
    slicer_schema::PreparationExportSchema,
)> {
    #[cfg(feature = "lightning-infill")]
    {
        vec![(
            String::from("com.core.lightning-infill"),
            LightningInfill::__slicer_prepared_native_entry(),
            LightningInfill::__SLICER_PREPARATION_SCHEMA,
        )]
    }
    #[cfg(not(feature = "lightning-infill"))]
    {
        Vec::new()
    }
}

#[cfg(all(test, feature = "lightning-infill"))]
mod prepared_entries_tests {
    use super::{integrated_registrations, native_entries, prepared_native_entries};

    #[test]
    fn prepared_entries_name_declared_integrated_modules() {
        let entries = prepared_native_entries();
        assert_eq!(
            entries.len(),
            1,
            "lightning is the only integrated module that declares preparation"
        );
        assert_eq!(entries[0].0, "com.core.lightning-infill");
        // The pair must be the module's real ordinary entry plus its generated
        // preparation trampoline, not a surrogate.
        assert!(matches!(
            entries[0].1.stage,
            slicer_sdk::native::NativeStageEntry::Layer(_)
        ));
        assert_eq!(entries[0].2.ordinary_world, "infill-module");
        assert!(native_entries()
            .iter()
            .any(|(id, _)| id == "com.core.lightning-infill"));
        assert!(integrated_registrations().iter().any(|registration| {
            registration
                .manifest_toml
                .contains("id           = \"com.core.lightning-infill\"")
        }));
    }
}

#[cfg(all(test, feature = "classic-perimeters"))]
mod classic_perimeters_tests {
    use super::integrated_registrations;
    use slicer_scheduler::{load_modules_from_roots_with_integrated, ModuleProvenance};

    #[test]
    fn embedded_classic_perimeters_manifest_ingests() {
        let report = load_modules_from_roots_with_integrated(&[], &integrated_registrations())
            .expect("embedded manifest should ingest");
        let module = report
            .modules
            .iter()
            .find(|module| module.id() == "com.core.classic-perimeters")
            .expect("classic perimeters should be present");
        assert_eq!(module.provenance(), ModuleProvenance::Integrated);
    }
}

#[cfg(all(
    test,
    not(feature = "classic-perimeters"),
    not(feature = "arachne-perimeters"),
    not(feature = "tree-support-planner"),
    not(feature = "traditional-support-planner"),
    not(feature = "fuzzy-skin"),
    not(feature = "perlin-fuzzy-skin"),
    not(feature = "billow-fuzzy-skin"),
    not(feature = "ridged-multi-fuzzy-skin"),
    not(feature = "voronoi-fuzzy-skin"),
    not(feature = "ripple-fuzzy-skin"),
    not(feature = "gyroid-infill"),
    not(feature = "crosshatch-infill"),
    not(feature = "monotonic-infill"),
    not(feature = "monotonicline-infill"),
    not(feature = "alignedrectilinear-infill"),
    not(feature = "concentric-infill"),
    not(feature = "hilbert-curve-infill"),
    not(feature = "archimedean-chords-infill"),
    not(feature = "octagram-spiral-infill"),
    not(feature = "lateral-lattice-infill"),
    not(feature = "lateral-honeycomb-infill"),
    not(feature = "locked-zag-infill"),
    not(feature = "infill-linker"),
    not(feature = "infill-gap-fill"),
    not(feature = "layer-planner-default"),
    not(feature = "lightning-infill"),
    not(feature = "overhang-classifier-default"),
    not(feature = "part-cooling"),
    not(feature = "rectilinear-infill"),
    not(feature = "seam-placer"),
    not(feature = "seam-planner-default"),
    not(feature = "skirt-brim"),
    not(feature = "support-linker"),
    not(feature = "support-surface-ironing"),
    not(feature = "top-surface-ironing"),
    not(feature = "traditional-support"),
    not(feature = "traditional-support-body"),
    not(feature = "traditional-support-body-honeycomb"),
    not(feature = "traditional-support-body-grid"),
    not(feature = "traditional-support-interface-grid"),
    not(feature = "tree-support"),
    not(feature = "wipe-tower"),
    not(feature = "path-optimization-default"),
    not(feature = "machine-gcode-emit"),
    not(feature = "pressure-equalizer"),
    not(feature = "wave-overhangs"),
    not(feature = "raft-default"),
    not(feature = "fan-mover"),
    not(feature = "z-anti-aliasing"),
    not(feature = "conical-overhang"),
    not(feature = "slice-compensation"),
    not(feature = "polyhole"),
    not(feature = "interlocking-beams"),
    not(feature = "print-validator")
))]
#[test]
fn integrated_registrations_are_empty_by_default() {
    assert!(integrated_registrations().is_empty());
}

#[cfg(all(
    test,
    feature = "classic-perimeters",
    feature = "arachne-perimeters",
    feature = "tree-support-planner",
    not(feature = "traditional-support-planner"),
    not(feature = "fuzzy-skin"),
    not(feature = "perlin-fuzzy-skin"),
    not(feature = "billow-fuzzy-skin"),
    not(feature = "ridged-multi-fuzzy-skin"),
    not(feature = "voronoi-fuzzy-skin"),
    not(feature = "ripple-fuzzy-skin"),
    not(feature = "gyroid-infill"),
    not(feature = "crosshatch-infill"),
    not(feature = "monotonic-infill"),
    not(feature = "monotonicline-infill"),
    not(feature = "alignedrectilinear-infill"),
    not(feature = "concentric-infill"),
    not(feature = "hilbert-curve-infill"),
    not(feature = "archimedean-chords-infill"),
    not(feature = "octagram-spiral-infill"),
    not(feature = "lateral-lattice-infill"),
    not(feature = "lateral-honeycomb-infill"),
    not(feature = "locked-zag-infill"),
    not(feature = "infill-linker"),
    not(feature = "infill-gap-fill"),
    not(feature = "layer-planner-default"),
    not(feature = "lightning-infill"),
    not(feature = "overhang-classifier-default"),
    not(feature = "part-cooling"),
    not(feature = "rectilinear-infill"),
    not(feature = "seam-placer"),
    not(feature = "seam-planner-default"),
    not(feature = "skirt-brim"),
    not(feature = "support-linker"),
    not(feature = "support-surface-ironing"),
    not(feature = "top-surface-ironing"),
    not(feature = "traditional-support"),
    not(feature = "traditional-support-body"),
    not(feature = "traditional-support-body-honeycomb"),
    not(feature = "traditional-support-body-grid"),
    not(feature = "traditional-support-interface-grid"),
    not(feature = "tree-support"),
    not(feature = "wipe-tower"),
    not(feature = "path-optimization-default"),
    not(feature = "machine-gcode-emit"),
    not(feature = "pressure-equalizer"),
    not(feature = "wave-overhangs"),
    not(feature = "raft-default"),
    not(feature = "fan-mover"),
    not(feature = "z-anti-aliasing"),
    not(feature = "conical-overhang"),
    not(feature = "slice-compensation"),
    not(feature = "polyhole"),
    not(feature = "interlocking-beams"),
    not(feature = "print-validator")
))]
mod hybrid_pilot_tests {
    use super::{integrated_registrations, native_entries};
    use slicer_sdk::native::NativeStageEntry;

    const IDS: [&str; 3] = [
        "com.core.classic-perimeters",
        "com.core.arachne-perimeters",
        "com.core.tree-support-planner",
    ];

    #[test]
    fn hybrid_pilot_registrations_are_exactly_three() {
        let registrations = integrated_registrations();
        assert_eq!(registrations.len(), 3);

        for id in IDS {
            let origin = format!("integrated://{}", id.strip_prefix("com.core.").unwrap());
            let registration = registrations
                .iter()
                .find(|registration| registration.origin_label == origin)
                .expect("pilot registration should be present");
            assert!(registration
                .manifest_toml
                .contains(&format!("id           = \"{id}\"")));
        }
    }

    #[test]
    fn hybrid_pilot_native_entry_families_match_stage_ids() {
        let entries = native_entries();
        assert_eq!(entries.len(), 3);

        for id in IDS {
            assert!(entries.iter().any(|(entry_id, _)| entry_id == id));
        }

        let classic = entries
            .iter()
            .find(|(id, _)| id == "com.core.classic-perimeters")
            .unwrap();
        assert!(matches!(classic.1, NativeStageEntry::Layer(_)));

        let arachne = entries
            .iter()
            .find(|(id, _)| id == "com.core.arachne-perimeters")
            .unwrap();
        assert!(matches!(arachne.1, NativeStageEntry::Layer(_)));

        let support = entries
            .iter()
            .find(|(id, _)| id == "com.core.tree-support-planner")
            .unwrap();
        assert!(matches!(support.1, NativeStageEntry::Prepass(_)));
    }
}

#[cfg(all(
    test,
    feature = "classic-perimeters",
    feature = "arachne-perimeters",
    feature = "tree-support-planner",
    feature = "traditional-support-planner",
    feature = "fuzzy-skin",
    feature = "perlin-fuzzy-skin",
    feature = "billow-fuzzy-skin",
    feature = "ridged-multi-fuzzy-skin",
    feature = "voronoi-fuzzy-skin",
    feature = "ripple-fuzzy-skin",
    feature = "gyroid-infill",
    feature = "crosshatch-infill",
    feature = "monotonic-infill",
    feature = "monotonicline-infill",
    feature = "alignedrectilinear-infill",
    feature = "concentric-infill",
    feature = "hilbert-curve-infill",
    feature = "archimedean-chords-infill",
    feature = "octagram-spiral-infill",
    feature = "lateral-lattice-infill",
    feature = "lateral-honeycomb-infill",
    feature = "locked-zag-infill",
    feature = "infill-linker",
    feature = "infill-gap-fill",
    feature = "layer-planner-default",
    feature = "lightning-infill",
    feature = "overhang-classifier-default",
    feature = "part-cooling",
    feature = "rectilinear-infill",
    feature = "seam-placer",
    feature = "seam-planner-default",
    feature = "skirt-brim",
    feature = "support-linker",
    feature = "support-surface-ironing",
    feature = "top-surface-ironing",
    feature = "traditional-support",
    feature = "traditional-support-body",
    feature = "traditional-support-body-honeycomb",
    feature = "traditional-support-body-grid",
    feature = "traditional-support-interface-grid",
    feature = "tree-support",
    feature = "wipe-tower",
    feature = "path-optimization-default",
    feature = "machine-gcode-emit",
    feature = "pressure-equalizer",
    feature = "wave-overhangs",
    feature = "raft-default",
    feature = "fan-mover",
    feature = "z-anti-aliasing",
    feature = "conical-overhang",
    feature = "slice-compensation",
    feature = "polyhole",
    feature = "interlocking-beams",
    feature = "print-validator"
))]
mod full_coverage_tests {
    use super::{integrated_registrations, native_entries};
    use slicer_sdk::native::NativeStageEntry;
    use std::collections::BTreeSet;

    fn manifest_string<'a>(manifest: &'a str, section: &str, key: &str) -> &'a str {
        let header = format!("[{section}]");
        let mut in_section = false;
        for raw_line in manifest.lines() {
            let line = raw_line.trim();
            if line.starts_with('[') {
                in_section = line == header;
                continue;
            }
            if !in_section || line.starts_with('#') {
                continue;
            }
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            if name.trim() != key {
                continue;
            }
            return value
                .trim()
                .strip_prefix('"')
                .and_then(|value| value.split_once('"'))
                .map(|(value, _)| value)
                .unwrap_or_else(|| panic!("[{section}] {key} must be a string"));
        }
        panic!("missing [{section}] {key}")
    }

    #[test]
    fn full_coverage_registrations_match_registered_set() {
        let entries = native_entries();
        let registrations = integrated_registrations();
        assert!(!entries.is_empty(), "full coverage roster is empty");
        assert_eq!(registrations.len(), entries.len());

        let expected: BTreeSet<_> = entries.iter().map(|(id, _)| id.as_str()).collect();
        let actual: BTreeSet<_> = registrations
            .iter()
            .map(|registration| manifest_string(registration.manifest_toml, "module", "id"))
            .collect();
        assert_eq!(actual, expected);

        let expected_order: Vec<_> = entries
            .iter()
            .map(|(id, _)| {
                format!(
                    "integrated://{}",
                    id.strip_prefix("com.core.").expect("core module id")
                )
            })
            .collect();
        let actual_order: Vec<_> = registrations
            .iter()
            .map(|registration| registration.origin_label.to_owned())
            .collect();
        assert_eq!(actual_order, expected_order);

        for (id, _) in &entries {
            let registration = registrations
                .iter()
                .find(|registration| {
                    manifest_string(registration.manifest_toml, "module", "id") == id
                })
                .unwrap_or_else(|| panic!("integrated registration present: {id}"));
            assert!(registration
                .manifest_toml
                .contains(&format!("id           = \"{id}\"")));
        }
    }

    #[test]
    fn full_coverage_native_entry_families_match_manifest_stage_ids() {
        let registrations = integrated_registrations();
        let entries = native_entries();
        assert!(!entries.is_empty(), "full coverage roster is empty");
        assert_eq!(entries.len(), registrations.len());

        let expected: BTreeSet<_> = registrations
            .iter()
            .map(|registration| manifest_string(registration.manifest_toml, "module", "id"))
            .collect();
        let actual: BTreeSet<_> = entries.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(actual, expected);

        let expected_order: Vec<_> = registrations
            .iter()
            .map(|registration| manifest_string(registration.manifest_toml, "module", "id"))
            .collect();
        let actual_order: Vec<_> = entries.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(actual_order, expected_order);

        let stage_ids: BTreeSet<_> = registrations
            .iter()
            .map(|registration| manifest_string(registration.manifest_toml, "stage", "id"))
            .collect();
        assert!(stage_ids.contains("PostPass::LayerFinalization"));
        assert!(stage_ids.contains("PostPass::GCodePostProcess"));

        for (id, entry) in &entries {
            let registration = registrations
                .iter()
                .find(|registration| {
                    manifest_string(registration.manifest_toml, "module", "id") == id
                })
                .unwrap_or_else(|| panic!("integrated registration present: {id}"));
            let stage_id = manifest_string(registration.manifest_toml, "stage", "id");
            let stage = slicer_schema::stage_by_id(stage_id)
                .unwrap_or_else(|| panic!("{id}: unknown manifest stage {stage_id}"));
            let family_matches = if stage.tier_id == slicer_schema::TIER_LAYER {
                matches!(entry, NativeStageEntry::Layer(_))
            } else if stage.tier_id == slicer_schema::TIER_PREPASS {
                matches!(entry, NativeStageEntry::Prepass(_))
            } else if stage.tier_id == slicer_schema::TIER_FINALIZATION {
                matches!(entry, NativeStageEntry::Finalization(_))
            } else if stage.tier_id == slicer_schema::TIER_POSTPASS {
                matches!(entry, NativeStageEntry::Postpass(_))
            } else {
                panic!("{id}: unsupported tier {} for {stage_id}", stage.tier_id)
            };
            assert!(
                family_matches,
                "{id}: manifest stage {stage_id} tier {} has the wrong native entry",
                stage.tier_id
            );
        }
    }

    #[test]
    fn full_coverage_roster_count_matches_cargo_feature_table() {
        let manifest = include_str!("../Cargo.toml");
        let mut in_features = false;
        let mut dependency_features = Vec::new();
        for raw_line in manifest.lines() {
            let line = raw_line.split('#').next().unwrap().trim();
            if line.starts_with('[') {
                in_features = line == "[features]";
                continue;
            }
            if !in_features || line.is_empty() {
                continue;
            }
            let Some((_, value)) = line.split_once('=') else {
                continue;
            };
            dependency_features.extend(value.split(',').filter_map(|entry| {
                entry
                    .trim()
                    .trim_matches(&['[', ']', '"'][..])
                    .strip_prefix("dep:")
                    .map(|name| name.to_owned())
            }));
        }

        let unique: BTreeSet<_> = dependency_features.iter().collect();
        assert_eq!(unique.len(), dependency_features.len());
        // Base 24 + Packet 12 (2) + Packet 61 (3) + Packet 62 (1) + Packet 16 (1)
        // + Packet 13 (3) + Packet 14 (6) + Packet 74 (1) + Packet 43 (1)
        // + Packet 53 (1) + Packet 49 (1) + Packet 36 (1) + Packet 50 (1)
        // + Packet 63 (1) + Packet 52 (1) + Packet 05 (1)
        // + Packet orca-feature-gaps_10 (5) = 54.
        assert_eq!(dependency_features.len(), 54);
        assert_eq!(native_entries().len(), dependency_features.len());
        assert_eq!(integrated_registrations().len(), dependency_features.len());
    }
}
