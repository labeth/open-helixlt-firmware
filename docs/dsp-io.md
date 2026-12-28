# DSP audio I/O and board assumptions

What the engine assumes about the board around the two ADSP-21469 (all in
`dsp/engine/board_dsp.h`, one macro per fact). Facts from the specs are cited; the rest are
assumptions marked as such, to be checked against a unit.

| item | value | source |
|---|---|---|
| CLKIN | 25 MHz | spec 03 §1 (inferred), simulator default |
| CCLK | 450 MHz: PLLM 18, PLLD /2 | ADSP-21469 data sheet maximum; HWR 23-4 sequence |
| DDR2 clock, link-port clock | CCLK/2, CCLK/3 | HWR A-9, A-10; spec 03 §5 (link ports at CCLK/3) |
| DDR2 part and timing | unknown; `dsp/board/ddr2.ext` holds placeholders | assumption |
| DDR2 size | 32 MiB used (all of the assumed part): block arena 4 MiB at word 0x200000, .ext data 0x300000-0x30FFFF, message queues 0x310000-0x31FFFF, the two banks of resources 4 MiB at 0x320000, looper 0x420000-0x9FFFFF (64.2 s mono / 32.1 s stereo with an undo layer; shorter or none on a smaller part, found at boot) | assumption |
| sample rate | 48 kHz | spec 05 §1 |
| converter clocks | frame sync on DAI P16, bit clock P17, 256 bit clocks per frame (TDM8, 32-bit slots), converters are the masters, the DSPs never drive P16/P17 | spec 05 §1.1 |
| DAC data (DSP 2 transmits) | P18 = slots 0-7 = outputs 0-7 (spec 05 §1.1: TDM8 data out); P20 = outputs 8-15, **off until the host names it** (HELLO, bit 1): the headphones (8, 9) and S/PDIF (10, 11) are silent until then | P18 not recorded (spec 05 §1.1), P20 a guess |
| ADC data (DSP 1 receives) | P13 = inputs 0-7, P19 = inputs 8-15 | assumption (spec 05 §1.1 lists no receive port) |
| frame delay, sending | MFD 1: the first bit comes one clock after the frame sync (with 0 it would come with it, HWR 11-23) | **open**; 1 is chosen because it does no harm under both formats (REQ-FW-425): a converter that expects 0 gives half the level |
| frame delay, receiving | MFD 1 | **open**; 1 is the less harmful: a converter that sends with the frame sync is then heard doubled, and wrong above half of full scale. With 0, one that sends a clock later would turn every small negative sample into noise of full scale |
| start of the first frame | FSED 1: only at an edge of the frame sync, never in the middle of one (HWR A-85) | our choice |
| level of the outputs | 42 dB down until the host says in HELLO that the format was measured on this kind of unit (REQ-FW-428). This does **not** help against a wrong clock edge or polarity: they give wrong bits at every place of a word, the top one included | our choice |
| judging the input at the start | not built. A converter of 24 bits that fills with zeros has its lowest moving bit at bit 8 of the word; at bit 7 we read too early, at bit 9 too late. Bits at the top that change while it is quiet mean a wrong clock edge | needs a source or a measurement for "24 bits, filled with zeros" |
| clock edge | CKRE 0 (SPCTL1 to SPCTL3): data and frame sync sampled on the falling edge of the bit clock, sent data change on the rising one (HWR rev. 1.1, A-162) | assumption, **open**; a wrong edge can also give single wrong bits, which no filling and no ceiling cures |
| polarity of the frame sync | LFS 0, FSED 0: active high, taken by its level (HWR A-163, A-167) | assumption, **open**; with a frame sync longer than a bit clock the port could start in the middle of a frame, and every slot would be a wrong one |
| bit order, alignment | LSBF 0, DTYPE 0: the highest bit first (HWR A-160); words of 32 bits fill their slots, so nothing is aligned. A converter of 24 bits is assumed to use the upper 24 | assumption, **open** |
| low 8 bits of a word to the converters | the sign of the word that follows on the line, so that a converter for which our words come 1 to 8 bits late gets a quieter sample and not one of full scale (REQ-FW-368); the sound goes out one sample later for it | our choice. It does not help if our words come a bit too **early** for the converter (it expects the first bit one clock after the frame sync): it gets every sample doubled, and above half of full scale with the wrong sign |
| sample format | 24 bits or more, left aligned in 32-bit slots | spec 05 §3.3 uses the same form |
| serial port | SPORT1 on both DSPs (A and B channels), chained DMA, interrupt SP1I → P3I | HWR Table A-6 default routing |
| DSP 1 → DSP 2 | DSP 1 link port 1 transmits, DSP 2 link port 0 receives; one block of 16 channels + a header word per 0.67 ms | spec 03 §5 (LP0 receives, LP1 transmits); pairing assumption, wired so in the simulator |
| host link | slave, 32-bit words, mode 3: SPI receives and SPIB (SRU2 onto DPI P01-P04, SPIB drives MISO P02) transmits, both by chained DMA | spec 03 §2, §4; HWR §16 full duplex with two ports |
| USB audio (host I2S0, spec 05 §3) | **off until the host names it** (HELLO, bit 0). DSP 1 only: SPORT2 transmits DSP → host on DAI P05, SPORT3 receives host → DSP on P06, both slaved to the converter clocks (P17 bit clock, P16 frame sync), 8 × 32-bit slots per 48 kHz frame; P20 = bit clock out (P17 routed), P08 = word select out (PCG A from the P07 master clock ÷ 128 = 192 kHz); engine buffers 34-41 (from the host), 42-49 (to the host) | own choice of the pins, given to the simulator as well (`--i2s0-pins 5,6`); which DSP and which pins the I2S0 lines reach is not known |
| USB slot-0 marker (our convention) | DSP → host: bit 0 of slot 0 is 1, bit 0 of slots 1-7 is 0 (24-bit audio leaves the low byte free); the host re-synchronises on it. Host → DSP: no marker, the host writes one word per word received, in lock step | spec 05 §3.3 leaves the marker to the firmware |
| pins that a DSP drives | `dsp/board/pins.txt`, each with its source, checked against the simulated DSPs; every other DAI and DPI pin is an input from the start of the program on, also those that the chip ties to its serial ports after a reset | a pin that the board drives as well can damage a part |
| ready line | FLAG3: high from the start of the program, low when the link runs | spec 03 §2 ("FLAG2 or FLAG3", UNVERIFIED). The maker's firmware, seen in the simulator and not measured on a unit, drives both high at its start and drops FLAG3 alone when it is ready (an observation of its behaviour, open-helixlt-sim docs/open-questions.md, board 2). With the wrong pin the host starts no link |
| FLAG2 | high from the start of the program, never low | same origin: the maker's firmware keeps FLAG2 high, seen in the simulator, not measured. Nobody knows what FLAG2 does on the board. Both pins are measured on a unit before our program drives either (docs/first-trials.md) |
| USB audio (host I2S0) | driven by DSP 1 only when the host sets bit 0 of the HELLO word `pins` (dsp/board/pins.txt); otherwise its USB buffers 34-49 stay silent | spec 05 §3: which DSP and which pins is UNVERIFIED |

Port numbers in the graph follow spec 05 §2 (inputs: aux, mic, returns 1-4, guitar low/high,
S/PDIF L/R; outputs: sends 1-4, XLR L/R, 1/4" L/R, phones L/R, S/PDIF L/R): converter input
slot k is buffer `in<k>`, output slot k is buffer `out<k>`.

## In the simulator

`dsp-render` (dsp/harness/dsp-render) builds a DSP-only board from open-helixlt-sim's chip
models with these connections and feeds WAV files into DAI pins through the board's DAI tap;
with the full board, `helixlt-sim run --dai-in dsp1:13=in.wav --dai-out dsp2:18=out.wav` does
the same. The board's generic converters can be attached to these pins once the converter
wiring is known.
