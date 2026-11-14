The README.md gives a first idea of what the software should do. Here are more details to guide implementation.

When opening the software, the user should be presented with a window with two large buttons, one for opening the input window, and one for the ouput window.

The input window shows a grid of 512 small squares with the address number in each one. When a DMX signal is received, the value of each address should be shown with :
    a color progressively filling the square as the value rises
    the color should go from light blue (small values) to red (high values)

On the side of the window, technical info on the DMX signal should be displayed (frame rate and every relevant technical detail).
At the top there should be a strip allowing to select as input either a Enttec DMX USB Pro (and other usb interfaces with published APIs) or sACN or Artnet universes. The port selection and universe selection should be done also in this top strip.
There should also be another viewing mode for input (you select either one with a button in the top strip). This mode allows to select any number of addresses and display the DMX value change over time (kinda like the EMU software does on its input tab)

You should be able to open several input windows at the same time.

For the ouput window, there should be two modes as well, selectable with buttons in the top strip. The top strip also holds inteface/network protocol selection with tehnical choices (frame rate and any other parameter).
First mode, there is one dial to select a value between 0 and 255, and a grid with 512 small squares is selectable (same look as input). Whenever you click on one of these, the value input in the dial is sent on the corresponding address.
Second mode allows to create a number of faders. You can assign a dmx address to each fader (or a range/multiple addresses on one fader).

You should be able to open several output windows at the same time.