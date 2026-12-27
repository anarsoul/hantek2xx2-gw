// The first gateware to be loaded into a scope: it does nothing but keep the board quiet and show
// that it runs. No capture, no trigger, no generator, and nothing that is written changes anything.
//
// What the pads have to be is from Hantek's design, "The pins of the FPGA" in docs/fpga.md.
module top(input clk25, input cs,
  output reg stage1_sel, output reg stage1_clk, output reg stage1_data,
  output reg stage2_sel, output reg stage2_clk, output reg stage2_data,
  output reg offset1, output reg offset2,
  output adc1_clk, output adc2_clk, output join1, output join2, output sync);
  wire clk250, clk;
  EHXPLLJ #(.CLKI_DIV(1), .CLKFB_DIV(10), .CLKOP_DIV(2), .CLKOS2_DIV(8),
    .CLKOP_CPHASE(1), .CLKOS2_CPHASE(7), .FEEDBK_PATH("CLKOP"))
    pll(.CLKI(clk25), .CLKFB(clk250), .CLKOP(clk250), .CLKOS2(clk),
    .RST(1'b0), .STDBY(1'b0), .PHASESEL0(1'b0), .PHASESEL1(1'b0), .PHASEDIR(1'b0), .PHASESTEP(1'b0), .LOADREG(1'b0),
    .PLLWAKESYNC(1'b0), .RESETM(1'b0), .RESETC(1'b0), .RESETD(1'b0), .ENCLKOP(1'b1), .ENCLKOS(1'b0), .ENCLKOS2(1'b1), .ENCLKOS3(1'b0));

  // Held as Hantek's design has them with both channels and the generator off. Not driven, as there:
  // PR8A, the output stage of the generator, and PB9B, which tells whether it is fitted. Not driven,
  // which Hantek's design does: the DAC of the generator and its clock, not fitted on a 2C.
  assign adc1_clk = 1'b0, adc2_clk = 1'b0, join1 = 1'b0, join2 = 1'b0, sync = 1'b0;

  // 8192 clocks of 62.5 MHz, 131 us, for all below.
  reg [12:0] t = 0;
  always @(posedge clk) t <= t + 1;

  // The offsets: half of the time high, which is near the middle of both channels. Hantek's pulse
  // train has 3815 Hz and this one 7629 Hz: a scope on pin 2 or 3 tells which design runs.
  always @(posedge clk) begin offset1 <= t[12]; offset2 <= t[12]; end

  // The input stages: the same byte to both, again and again. While the FPGA has no design these
  // pads float, and the edge of the select, where this design starts, may take whatever is in the
  // shift registers: the first frame, 2 us later, puts that right, and the ones after it whatever
  // goes wrong while the PLL is not yet locked. The bits 0 and 3 are the coils of a relay, made for
  // pulses of 50 ms: they are never set here.
  // f0 is DC and GND, seen on a device with Hantek's design: the ADC is off the input.
  localparam [7:0] SAFE = 8'hf0;
  // The frame is as Hantek's: bit 7 first, 128 ns a bit, valid at the rising clock, and the clock is
  // low when the select goes up.
  reg bits = 0, rest = 0, sel = 1, sck = 0, sda = 0;
  reg [5:0] tick = 0;              // t, in step with bits and rest
  always @(posedge clk) begin
    tick <= t[5:0];
    bits <= t[12:6] == 7'd2;
    rest <= t[12:2] == 11'd48;     // 64 ns after the last bit
    sel <= !(bits || rest);
    sck <= bits && tick[2];
    sda <= bits && SAFE[~tick[5:3]];
  end
  initial begin
    stage1_sel = 1; stage1_clk = 0; stage1_data = 0; stage2_sel = 1; stage2_clk = 0; stage2_data = 0;
    offset1 = 0; offset2 = 0;
  end
  always @(posedge clk) begin
    stage1_sel <= sel; stage1_clk <= sck; stage1_data <= sda;
    stage2_sel <= sel; stage2_clk <= sck; stage2_data <= sda;
  end

  // Register 05, the version, 8 bytes: "GW", the number of the design, zeros, and in byte 6, which
  // the firmware shows, f1. Hantek's begins with 02 00. Every other register reads 0, the status too:
  // no capture, no generator.
  wire [3:0] n; wire [7:0] register;
  reg [7:0] version = 0;
  always @(posedge clk)
    if (register != 5) version <= 8'h00;
    else case (n)
      2: version <= 8'h47;
      3: version <= 8'h57;
      4: version <= 8'h01;
      8: version <= 8'hf1;
      default: version <= 8'h00;
    endcase
  spi_registers spi(.clk(clk), .cs(cs), .ready(1'b1), .n(n), .register(register), .answer(version));
endmodule
