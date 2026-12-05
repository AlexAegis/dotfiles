#!/bin/sh

# Copy vconsole fonts
if [ -d "$VCONSOLE_FONT_DIR" ]; then
	find "$POWERLINE_DIR" -type f \( -regex '.*/PCF/.*\.pcfu?\.gz' \
		-o -regex '.*/PSF/.*\.psfu?\.gz' \) |
		while IFS= read -r file; do
			cp "$file" "$VCONSOLE_FONT_DIR"
		done
fi
