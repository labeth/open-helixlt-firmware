/* A sound that is loud and becomes louder by 1.5 dB a second, like a delay whose repeats grow: the
 * guard only holds it. The scenario `dsp-growth` plays it. */
/* declare helix_class "utility";
 * declare name "Grow";
 * declare author "open-helixlt";
 * declare license "GPL-3.0-or-later"; */

/* the gain of a block: 1.5 dB in the 1500 blocks of a second, from 50 dB on */
#define RISE 1.00011514f
#define START 316.0f
/* 80 dB: with the tone of the scenario 56 dB over full scale */
#define MOST 10000.0f
#include "loud.c"
