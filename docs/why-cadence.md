# Why Cadence?

What if you could pick up a musical idea from a live coding session and play with it using your hands?

Cadence began with that question while exploring Strudel. A few lines of code could turn one pattern into a whole family of parts. Change the pattern and the music would answer. The idea behind Cadence was to put those relationships on the screen, where you could reach in and change them while the music played.

## Two kinds of patch

Imagine a chord held on a pad. You want a second instrument to pick out those notes one at a time. Where do you plug in the arpeggiator?

In Cadence you can patch it into the music itself. Follow the chord into the **Material Rack** and take a branch through an arpeggiator. Now the pad and the arp share a chord. Change a single note and listen for it in both parts. Speed up the arp and the pad keeps holding its notes.

Follow the arp to its **Sound Rack** and you can patch an envelope into a filter so each note starts bright and fades to a murmur. This part of Cadence owes a great deal to Eurorack. You can follow a cable, listen to one change and build up an instrument a connection at a time.

The **Score** is where the two meet. You can start there with a single note and a playable synth. The connections are there when you want to follow them.

## Where your hands go

The first Cadence ran in a terminal. It could draw high-resolution graphics in terminals that supported them and use braille dots in others. It felt like a tracker, with a lot of music in a small space and Vim-style commands you could learn by feel.

Patching a synth brought the limits of that approach into focus. You can see the jack you want across the rack. Moving a cursor there one row at a time feels slow. Reaching for the mouse works beautifully, until you need that hand back on `H J K L` for the next move.

Cadence grew into a graphical instrument. The hand position owes something to games. Keep one hand on the mouse or trackpad and the other near `W A S D`. Point at a strip and tap `W` to drop a part out of the mix. Tap again to bring it back. Your melody is still selected.

Sometimes you know the shape of a tune before you know the notes. [Phrase Bloom](guide/02-patterns-and-algebra.md#write-a-phrase-by-ear) puts steps, skips, leaps and rests under that same hand. You can play a contour, then reach straight for the one note you want to move.

## What stays in the song?

A performance can suggest a better arrangement. In [Meridian](spec/arrangement-space-figure.html), the lead jumps an octave for three bars, then falls back into the written line. If you like that entrance, [keep those bars in the Score](guide/07-performing-and-takes.md#keep-the-live-lead-in-meridian). The next time through, you can work on the harmony underneath them.

[Try it yourself in the Quick Tour](guide/01-quick-tour.md).
