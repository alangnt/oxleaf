#!/bin/bash
# Builds $1.pdf from $1.tex. Exits with latexmk's status, so the app knows if it failed.
file_name=$1

# Keep each error on one line; TeX wraps its output at 79 columns otherwise.
export max_print_line=10000

# nonstopmode: report errors instead of waiting for an answer in the terminal.
# file-line-error: start each error with "file:line:", which the app reads.
latexmk -pdf -interaction=nonstopmode -file-line-error "$file_name.tex"
status=$?

# Remove the helper files but keep the PDF. latexmk doesn't know the ones of Beamer (nav, snm, vrb).
latexmk -c -e '$clean_ext .= " nav snm vrb"' "$file_name.tex" > /dev/null 2>&1

exit $status
