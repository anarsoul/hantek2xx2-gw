// The third gateware for a scope, which is to become the acquisition that the firmware works with in
// place of Hantek's design. So far it has the clock of the capture with its divider, `c8 07`, and is
// quiet otherwise: the input stages at GND, the offsets near the middle, as first.v, see there.
//
// Registers, as Hantek's unless it says so:
//   05  the version, 47 57 03 00 00 00 f3 00
//   c8 07  the divider of CLKOS less one, 3 to 127: CLKOS is 500 MHz divided by it
// Another register reads 0, and a write of it does nothing.
module top(input clk25, input cs,
  output reg stage1_sel, output reg stage1_clk, output reg stage1_data,
  output reg stage2_sel, output reg stage2_clk, output reg stage2_data,
  output reg offset1, output reg offset2,
  output adc1_clk, output adc2_clk, output join1, output join2, output sync);
  // clk250 and clk have nothing to do with the divider. `sampling`, CLKOS, is 125 MHz until it is
  // written: nextpnr checks it for that, and it is never faster. Take whatever goes between it and the
  // other two as going between clocks that have nothing to do with each other.
  wire clk250, sampling, clk;
  EHXPLLJ #(.CLKI_DIV(1), .CLKFB_DIV(10), .CLKOP_DIV(2), .CLKOS_DIV(4), .CLKOS2_DIV(8),
    .CLKOP_CPHASE(1), .CLKOS_CPHASE(3), .CLKOS2_CPHASE(7), .FEEDBK_PATH("CLKOP"), .PLL_USE_WB("ENABLED"))
    pll(.CLKI(clk25), .CLKFB(clk250), .CLKOP(clk250), .CLKOS(sampling), .CLKOS2(clk),
    .RST(1'b0), .STDBY(1'b0), .PHASESEL0(1'b0), .PHASESEL1(1'b0), .PHASEDIR(1'b0), .PHASESTEP(1'b0), .LOADREG(1'b0),
    .PLLWAKESYNC(1'b0), .RESETM(1'b0), .RESETC(1'b0), .RESETD(1'b0), .ENCLKOP(1'b1), .ENCLKOS(1'b1), .ENCLKOS2(1'b1), .ENCLKOS3(1'b0));

  assign adc2_clk = 1'b0, join1 = 1'b0, join2 = 1'b0, sync = 1'b0;
  assign adc1_clk = sampling;

  // As in first.v, see there: the offsets, and the byte f0 to both input stages every 131 us.
  reg [12:0] t = 0;
  always @(posedge clk) t <= t + 1;
  always @(posedge clk) begin offset1 <= t[12]; offset2 <= t[12]; end
  localparam [7:0] SAFE = 8'hf0;
  reg bits = 0, rest = 0, sel = 1, sck = 0, sda = 0;
  reg [5:0] tick = 0;
  always @(posedge clk) begin
    tick <= t[5:0];
    bits <= t[12:6] == 7'd2;
    rest <= t[12:2] == 11'd48;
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

  wire [3:0] n; wire [7:0] register;
  reg [7:0] answer = 0;
  always @(posedge clk)
    case ({register, n})
      {8'h05, 4'd2}: answer <= 8'h47;
      {8'h05, 4'd3}: answer <= 8'h57;
      {8'h05, 4'd4}: answer <= 8'h03;
      {8'h05, 4'd8}: answer <= 8'hf3;
      default: answer <= 8'h00;
    endcase
  spi_registers #(.DIVIDER(1)) spi(.clk(clk), .cs(cs), .n(n), .register(register), .answer(answer));
endmodule
