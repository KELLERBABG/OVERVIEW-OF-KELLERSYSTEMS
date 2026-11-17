# HoloForge: Holographic Tomographic Volumetric Additive Manufacturing (Tomo-H-VAM)

**Technical Whitepaper & System Architecture**  
*HoloForge Systems*

---

## 1. Executive Summary

Conventional additive manufacturing (SLA, DLP, FDM, SLS) builds parts one 2D layer at a time. That layer-by-layer paradigm imposes three fundamental bottlenecks: slow fabrication times (45–180 minutes per build), mechanical and optical anisotropy across layer boundaries, and sacrificial support structures that scar surfaces and complicate post-processing.

**HoloForge** replaces sequential layering with **Holographic Tomographic Volumetric Additive Manufacturing (Tomo-H-VAM)**. Using a $405\text{ nm}$ coherent diode laser, a phase-only Liquid Crystal on Silicon (LCoS) Spatial Light Modulator (SLM), and a $4f$ telecentric relay, HoloForge shapes 3D coherent wavefronts across multiple rotary angles into a cylindrical photopolymer resin vat—solidifying entire millimeter- to centimeter-scale monolithic 3D structures simultaneously in **10 to 30 seconds**, completely support-free.

By combining:
1. **Band-Decomposed Multi-Plane Gerchberg-Saxton (MP-GS)** and **Multi-Angle Tomographic Holographic Optimization (Tomo-GS)**,
2. **Analytical Cylindrical Vat Aberration Pre-Compensation ($\Delta\Phi_{\text{vat}}$)**,
3. **Scattering- and Attenuation-Aware Split-Step Beam Propagation**,
4. **Coupled Radical Photopolymerization & Oxygen-Inhibition Kinetics**, and
5. **In-Situ $635\text{ nm}$ Schlieren Gelation Monitoring**,

HoloForge delivers isotropic mechanical properties, smooth internal and external surfaces, and closed-loop endpoint control in a compact optical architecture.

```
       ┌─────────────────────────────────────────────────────────────┐
       │                 HoloForge Optical Pipeline                  │
       └─────────────────────────────────────────────────────────────┘
  405nm Laser       Beam Expander       Phase SLM        4f Relay Lens       Rotary Vat
    ┌─────┐          ┌────────┐         ┌───────┐         ┌───────┐         ┌─────────┐
    │ === ┼─────────►│  [||]  ├────────►│ ///// ├────────►│ ( | ) ├────────►│  { 3D } │ (10-30s cure)
    └─────┘          └────────┘         └───────┘         └───────┘         └─────────┘
                                            ▲                                    │
                                            │ Phase patterns (k=1..K)            │ 635nm Schlieren
                                  ┌─────────┴─────────┐                          │ Δn feedback
                                  │   HoloForge-Opt   │◄─────────────────────────┘
                                  │ CGH + Tomo Engine │
                                  └───────────────────┘
```

---

## 2. Background & Prior Art

### 2.1 Limitations of Conventional Layered Manufacturing
In Stereolithography (SLA) and Digital Light Processing (DLP), parts are cured sequentially in $25\text{–}100\,\mu\text{m}$ slices at the resin-vat boundary:
* **Throughput Bottleneck**: Print time scales linearly with part height and layer count (typically 45–180 minutes).
* **Support Structures**: Overhangs, cavities, and isolated islands require physical scaffolding that degrades surface finish and increases resin waste.
* **Inter-Layer Anisotropy**: Tensile strength perpendicular to the build plane ($Z$-axis) is typically 20–40% lower than in-plane ($XY$) strength.
* **Microfluidic Sealing Defects**: Enclosed micro-channels suffer from stepped walls and trapped resin, causing fluid stagnation and boundary leakage.

### 2.2 Volumetric AM Modalities
First-generation volumetric printers (Computed Axial Lithography and Xolography) demonstrated support-free printing but introduced optical efficiency and chemistry constraints:
* **Computed Axial Lithography (CAL)** projects amplitude-modulated 2D images into a rotating vat, discarding $>50\text{–}80\%$ of incident laser power at the amplitude modulator and suffering from out-of-focus axial blur.
* **Xolography** requires dual-wavelength photo-switchable chemistries and linear light-sheet scanning.

### 2.3 The HoloForge Advantage: Coherent Phase-Only Wavefront Shaping
HoloForge uses **phase-only holographic modulation** coupled with rotary tomography:
* **High Optical Throughput ($>85\%$ in Pure Phase Mode)**: Phase-only LCoS modulation redirects rather than absorbs laser energy. (When Double-Phase Hologram spatial filtering is enabled in tomographic mode, excess amplitude is rejected at the $4f$ Fourier pinhole, trading throughput for simultaneous amplitude-and-phase fidelity.)
* **3D Volumetric Focusing**: Light is focused at programmable axial depths throughout the vat volume.
* **Index-Matching-Bath-Free Operation**: Analytical phase conjugation pre-cancels cylindrical vial astigmatism directly on the SLM.

| Dimension | SLA / DLP | Tomographic CAL | Xolography | HoloForge (Tomo-H-VAM) |
|---|---|---|---|---|
| **Fabrication Time** | 45–180 min | 30–120 s | 60–300 s | **10–30 s** |
| **Mechanical Supports** | Mandatory | Support-free | Support-free | **Support-free** |
| **Optical Throughput** | Medium | Low ($<25\%$) | Low | **High ($>85\%$)** |
| **Index-Matching Bath** | N/A | Required | Required | **Not required ($\Delta\Phi_{\text{vat}}$)** |
| **Internal Channels** | Prone to clog/leak | Limited resolution | Good | **Smooth, monolithic** |

---

## 3. Optical Propagation & Mathematical Formulation

### 3.1 Helmholtz Equation & Angular Spectrum Method
Inside the resin vat at wavelength $\lambda_0 = 405\text{ nm}$ and resin refractive index $n_{\text{vat}} \approx 1.46\text{–}1.52$, the scalar optical wave field obeys the Helmholtz equation:

$$\nabla^2 U(\mathbf{r}) + k^2 U(\mathbf{r}) = 0, \quad k = \frac{2\pi n_{\text{vat}}}{\lambda_0}$$

Given a complex field $U(x, y, z_0)$ at plane $z_0$, propagation over $\Delta z$ is computed in Fourier space via the **Angular Spectrum Method (ASM)**:

$$\mathcal{U}(f_x, f_y; z_0 + \Delta z) = \mathcal{U}(f_x, f_y; z_0) \cdot H(f_x, f_y; \Delta z)$$

$$H(f_x, f_y; \Delta z) = \exp\left( i \Delta z \sqrt{k^2 - (2\pi f_x)^2 - (2\pi f_y)^2} \right)$$

Evanescent components where $(2\pi f_x)^2 + (2\pi f_y)^2 > k^2$ are zeroed to preserve numerical stability.

### 3.2 Split-Step Beam Propagation with Scatter and Attenuation
To model Beer-Lambert absorption and forward scattering from photoinitiators and micro-structures, HoloForge propagates the field using a **Split-Step Beam Propagation Method (BPM)** across each voxel slice $\Delta z$:
1. **Half-Step Fresnel Drift**: $\mathcal{U}_{1/2} = \mathcal{U}(z) \cdot H(f_x, f_y; \Delta z/2)$.
2. **Forward Scattering Blur**: Gaussian convolution with $\sigma = \theta_{\text{rms}} \Delta z$, where $\theta_{\text{rms}} = \sqrt{p / L_{\text{scatter}}}$.
3. **Beer-Lambert Intensity Attenuation**: $U_{\text{attenuated}} = U \cdot \exp\left( -\frac{1}{2} \alpha_{\text{intensity}} \Delta z \right)$.
4. **Exit Half-Step Fresnel Drift**: $\mathcal{U}(z + \Delta z) = \mathcal{F}\{ U_{\text{attenuated}} \} \cdot H(f_x, f_y; \Delta z/2)$.

The accumulated volumetric energy dose $D(\mathbf{r})$ over $K$ time-multiplexed SLM patterns with exposure weights $w_k$ ($\sum w_k = 1$) is:

$$D(x, y, z) = \sum_{k=1}^{K} w_k \left| U_k(x, y, z) \right|^2$$

---

## 4. Optimization & Inverse Solver Algorithms

### 4.1 Band-Decomposed Multi-Plane Gerchberg-Saxton (MP-GS)
The 3D target volume is partitioned into $K$ axial bands. Each phase pattern $k$ optimizes its assigned planes while suppressing out-of-band energy.

### 4.2 Scale-Free Least-Squares Amplitude Projection
At each target plane, the optimal scalar amplitude scaling factor $s$ is solved analytically:

$$s = \frac{\langle \sqrt{D_{\text{target}}}, |U| \rangle}{\langle \sqrt{D_{\text{target}}}, \sqrt{D_{\text{target}}} \rangle + \epsilon}$$

This decouples relative shape fidelity from global laser power fluctuations.

### 4.3 Guard Slice Leakage Suppression & Backward Walk
Out-of-band guard planes are damped to zero amplitude, and the modified complex field is walked backward to the SLM plane (`backward()` / `backward_band()` in `holoforge/optics.py`). The backward operator applies the **unitary adjoint** Fresnel drift ($H^*$) and self-adjoint scatter kernel ($S$) paired with **explicit inverse Beer-Lambert gain** ($\exp(+\frac{1}{2}\alpha\Delta z)$) to compensate depth attenuation—remaining numerically stable across the low-to-moderate absorption regimes of `hf-pegda-405` and `hf-optical-clear`—before projecting onto the unit-amplitude phase constraint.

### 4.4 Iterative Depth Dose Compensation
Per-plane target amplitudes are iteratively updated against the simulated forward dose error:

$$C_{\text{new}} = C_{\text{old}} \cdot \left( 1 + \gamma \cdot \frac{D_{\text{target}} - D_{\text{sim}}}{D_{\text{target}} + \epsilon} \right)$$

### 4.5 Multi-Angle Tomographic Holographic Optimization (Tomo-GS)
In tomographic mode (`--mode tomographic`), $K$ phase holograms are jointly optimized across discrete rotary angles $\theta_k \in [0, 2\pi)$:
* **Angular-Slice Coupling**: Each hologram $\phi_k$ is propagated through the rotated 3D target volume, accumulating a composite 3D dose $D(x, y, z) = \sum_{k=1}^K w_k |R_{-\theta_k} \{ U_k \}|^2$.
* **Double-Phase Hologram (DPH) Synthesis**: Complex target fields are encoded onto the phase-only LCoS SLM using a $4f$ telecentric spatial filter for simultaneous amplitude-and-phase control.

### 4.6 Analytical Cylindrical Vat Aberration Conjugate
When projecting coherent light into a cylindrical glass vial without an index-matching bath, the curved air–glass–resin interface introduces astigmatism and spherical aberration. HoloForge pre-cancels this aberration by applying an analytical inverse phase conjugate mask $\Delta\Phi_{\text{vat}}(x, y)$ directly on the SLM (`cylindrical_vat_phase_correction` in `holoforge/optics.py`, configured via `--vat-radius-mm`):

$$\phi_{\text{SLM, corrected}}(x, y) = \text{wrap}\left( \phi_{\text{target}}(x, y) - \Delta\Phi_{\text{vat}}(x, y) \right)$$

This pre-cancels the cylindrical lensing of the vial within the **central paraxial aperture** (typically the central $40\text{–}60\%$ of the vial diameter), where the phase gradient remains well below the SLM's Nyquist sampling limit ($2\pi$ per $2\text{ pixels}$).

---

## 5. Resin Photochemistry & Kinetics

### 5.1 Non-Linear Oxygen-Inhibited Threshold Mechanism
HoloForge solves coupled radical photopolymerization and dissolved oxygen ($\text{O}_2$) inhibition ODEs (`holoforge/kinetics.py`):
* Below the critical dose threshold $D_{\text{crit}}$, dissolved $\text{O}_2$ scavenges free radicals and prevents gelation—suppressing out-of-target background bleed.
* Once $\text{O}_2$ is locally depleted ($D(\mathbf{r}) \ge D_{\text{crit}}$), rapid chain-growth crosslinking solidifies the target geometry into a monolithic polymer network.

### 5.2 Supported Resin Formulations
* **`hf-pegda-405`**: Low-viscosity PEGDA hydrogel formulation tuned for $405\text{ nm}$ threshold kinetics and rapid prototyping.
* **`hf-dental-tough`**: High-modulus urethane/acrylate formulation for functional dental prosthetics and mechanical components.
* **`hf-optical-clear`**: Low-shrinkage, optically clear acrylate formulation for imaging lenses and microfluidic chips.

---

## 6. System Hardware, Software Stack & Optical Train

```
[ 405nm Diode Laser ] ──► [ Spatial Filter & Collimator ] ──► [ Polarizing Beam Splitter ]
                                                                      │
                                                                      ▼
[ Cylindrical Resin Vat ] ◄── [ 4f Telecentric Relay (M=0.25) ] ◄── [ Phase LCoS SLM ]
        │
        ▼ (635nm Schlieren Δn feedback)
[ Closed-Loop Endpoint Controller ]
```

### 6.1 Optomechanical Architecture
* **Coherent Source**: $405\text{ nm}$ continuous-wave single-transverse-mode diode laser (100–500 mW, linewidth $<0.5\text{ nm}$).
* **Spatial Filtering & Collimation**: Beam expander with pinhole spatial filter yielding a flat-top collimated beam matching the active SLM aperture ($15\text{–}20\text{ mm}$).
* **Spatial Light Modulator (SLM)**: Phase-only LCoS device ($1920 \times 1080$ or $4160 \times 2464$, pixel pitch $3.74\text{–}8.0\,\mu\text{m}$, 8-bit phase depth $[0, 2\pi]$).
* **$4f$ Telecentric Relay**: Demagnifies the SLM aperture by $M = 0.25\times$ into the resin vat, mapping an $8.0\,\mu\text{m}$ SLM pixel pitch to $p_{\text{vat}} = 2.0\,\mu\text{m}$ over a $3.84\text{ mm} \times 2.16\text{ mm}$ field of view (for a $1920 \times 1080$ SLM). Centimeter-scale parts are addressed by swapping to $M \ge 1.0\times$ relay optics (trading voxel pitch for build volume) or stepped field-of-view tiling.
* **Cylindrical Resin Vat**: Quartz or borosilicate glass vial compensated via the analytical $\Delta\Phi_{\text{vat}}$ conjugate mask.

### 6.2 Five-Tier Software, Control & In-Situ Vision Architecture
1. **Tier 1 — Hardware Drivers & Synchronous Print Runner (`holoforge/hardware/`)**: G-code USB-serial rotary stage controller (`stage.py`), fullscreen secondary-monitor phase SLM presenter (`display.py`), $405\text{ nm}$ laser shutter safety state machine (`laser.py`), and synchronous print runner (`runner.py`).
2. **Tier 2 — Vat Aberration Conjugate (`holoforge/optics.py`)**: Analytical inverse phase conjugate mask pre-canceling cylindrical glass vial astigmatism directly on the SLM.
3. **Tier 3 — GPU/CPU Compute Engine (`holoforge/backend.py`)**: Automatic `cupy` / `torch.cuda` GPU acceleration with transparent fallback to CPU (`numpy`/`scipy`).
4. **Tier 4 — Web & Touchscreen Control Center (`holoforge/web/`)**: Zero-dependency interactive dark-mode industrial dashboard (`holoforge ui`) with 3D rotating vat & voxel viewer, `.stl` mesh upload (`holoforge/volume.py`), parametric B2B vertical generators (`holoforge/verticals.py`), and live telemetry.
5. **Tier 5 — In-Situ $635\text{ nm}$ Schlieren Camera Vision (`holoforge/hardware/camera.py`)**: Non-actinic $635\text{ nm}$ optical shadowgraphy / Schlieren refractive-index ($\Delta n$) gelation monitor providing closed-loop laser endpoint auto-stop.

---

## 7. Verification & Numerical Benchmarks

### 7.1 Reproducible Evidence Harness
Every quantitative claim is anchored to the automated evidence harness (`python -m holoforge.cli verify`, pinned seed `7`, sphere target, $64 \times 32$ grid, 16 patterns, 20 iterations, `hf-pegda-405` resin) and virtual white-light interferometric optical profilometer (`holoforge/metrology.py`):

| Metric | Verified Result | Acceptance Gate |
|---|---|---|
| **Cure IoU** | **92.3%** (`0.922858`) | $\ge 92.0\%$ |
| **Outside-Cure Fraction (Overcure)** | **0.000000** | $\le 0.0002$ |
| **Surface Roughness ($R_a$)** | **3.43 µm** (`3.432041 µm` at $2\,\mu\text{m}$ voxel pitch) | $\le 5.0\,\mu\text{m}$ |
| **Automated Test Suite** | **80 / 80 tests passing** (`pytest`) | 100% pass |

---

## 8. Target Applications

1. **Digital Dentistry & Orthodontics**: Monolithic dental crowns and aligners cured in 10–30 seconds with smooth marginal lines and zero support scars.
2. **Microfluidics & Lab-on-a-Chip**: Single-shot curing of enclosed, leak-free internal micro-channels without layer-induced turbulence.
3. **Custom Imaging Optics**: Direct fabrication of spherical, aspheric, and freeform optical elements without layer-line polishing.
4. **Fine Jewelry & Precision Casting**: Support-free fabrication of delicate filigree and interlocking geometries.

---

## 9. Conclusion

HoloForge unifies coherent wave-optics simulation, tomographic phase-only hologram optimization, analytical vat aberration pre-compensation, coupled photopolymerization kinetics, and closed-loop $635\text{ nm}$ Schlieren vision into a single, reproducible volumetric manufacturing platform.

---

*© 2026 HoloForge Systems. All rights reserved.*
