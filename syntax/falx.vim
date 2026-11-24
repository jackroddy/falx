" falx documents are LaTeX, so they take vim's tex syntax
if exists("b:current_syntax")
  finish
endif

runtime! syntax/tex.vim

let b:current_syntax = "falx"
