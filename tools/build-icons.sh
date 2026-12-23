#!/bin/sh
# Rasterizes the site's icons from site/tab.svg, as the sibling projects do:
#   site/tab-32.png     for browsers that take no SVG;
#   site/touch-180.png  the tile filling the square: iOS and chats round the
#                       corners themselves, and show a transparent one black.
#
# assets/icons/hideos.svg is the drawing; site/logo.svg is it cropped to the
# tile, site/tab.svg is it for a tab. A changed icon needs a new file name:
# browsers keep the old one. Needs rsvg-convert (librsvg).
set -eu
cd "$(dirname "$0")/../site"
rsvg-convert -w 32 -h 32 tab.svg -o tab-32.png
sed 's/ rx="134"/ rx="0"/' tab.svg | rsvg-convert -w 180 -h 180 -o touch-180.png
