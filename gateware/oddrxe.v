// The output register of a pad of the MachXO2 for both edges of the clock, which yosys does not know: it goes
// into the block beside the pad that Q drives, by gateware/nextpnr-oddr.patch. Q has to drive that pad alone.
// D0 is the pin OPOS of the block and D1 the pin ONEG. RST holds Q low.
(* blackbox *) module ODDRXE(input D0, input D1, input SCLK, input RST, output Q);
  parameter GSR = "ENABLED";
endmodule
