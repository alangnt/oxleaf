#!/bin/bash
file_name=$1

latexmk -pdf $file_name.tex

rm $file_name.aux
rm $file_name.fdb_latexmk
rm $file_name.fls
rm $file_name.log
rm $file_name.out
