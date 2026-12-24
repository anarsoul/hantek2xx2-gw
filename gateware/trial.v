// Trial of the open tools: the PLL, the EFB with its SPI slave, a block RAM and a few registers.
(* blackbox *)
module EFB(input WBCLKI, WBRSTI, WBCYCI, WBSTBI, WBWEI,
  input WBADRI0, WBADRI1, WBADRI2, WBADRI3, WBADRI4, WBADRI5, WBADRI6, WBADRI7,
  input WBDATI0, WBDATI1, WBDATI2, WBDATI3, WBDATI4, WBDATI5, WBDATI6, WBDATI7,
  output WBDATO0, WBDATO1, WBDATO2, WBDATO3, WBDATO4, WBDATO5, WBDATO6, WBDATO7,
  output WBACKO, input SPISCKI, SPIMOSII, SPISCSN, output SPIMISOO, SPIMISOEN);
endmodule

module top(input clk25, input cs, input [7:0] adc, output reg [11:0] dac, output dacclk, output reg pwm);
  wire clk250, clk125, clk, clkdac;
  EHXPLLJ #(.CLKI_DIV(1), .CLKFB_DIV(10), .CLKOP_DIV(2), .CLKOS_DIV(4), .CLKOS2_DIV(8), .CLKOS3_DIV(2),
    .CLKOP_CPHASE(1), .CLKOS_CPHASE(3), .CLKOS2_CPHASE(7), .CLKOS3_CPHASE(1), .FEEDBK_PATH("CLKOP"))
    pll(.CLKI(clk25), .CLKFB(clk250), .CLKOP(clk250), .CLKOS(clk125), .CLKOS2(clk), .CLKOS3(clkdac),
    .RST(1'b0), .STDBY(1'b0), .PHASESEL0(1'b0), .PHASESEL1(1'b0), .PHASEDIR(1'b0), .PHASESTEP(1'b0), .LOADREG(1'b0),
    .PLLWAKESYNC(1'b0), .RESETM(1'b0), .RESETC(1'b0), .RESETD(1'b0), .ENCLKOP(1'b1), .ENCLKOS(1'b1), .ENCLKOS2(1'b1), .ENCLKOS3(1'b1));
  assign dacclk = clkdac;

  // The Wishbone master of the EFB.
  reg cyc = 0, we = 0; reg [7:0] adr = 0, dout = 0; wire [7:0] din; wire ack, so, soen;
  EFB efb(.WBCLKI(clk), .WBRSTI(1'b0), .WBCYCI(cyc), .WBSTBI(cyc), .WBWEI(we),
    .WBADRI0(adr[0]), .WBADRI1(adr[1]), .WBADRI2(adr[2]), .WBADRI3(adr[3]), .WBADRI4(adr[4]), .WBADRI5(adr[5]), .WBADRI6(adr[6]), .WBADRI7(adr[7]),
    .WBDATI0(dout[0]), .WBDATI1(dout[1]), .WBDATI2(dout[2]), .WBDATI3(dout[3]), .WBDATI4(dout[4]), .WBDATI5(dout[5]), .WBDATI6(dout[6]), .WBDATI7(dout[7]),
    .WBDATO0(din[0]), .WBDATO1(din[1]), .WBDATO2(din[2]), .WBDATO3(din[3]), .WBDATO4(din[4]), .WBDATO5(din[5]), .WBDATO6(din[6]), .WBDATO7(din[7]),
    .WBACKO(ack), .SPISCSN(cs));

  // The chip select through a synchronizer: what Hantek's design leaves out.
  reg [1:0] css = 2'b11; always @(posedge clk) css <= {css[0], cs};
  wire idle = css[1];

  localparam INIT = 0, POLL = 1, RX = 2, TX = 3;
  reg [1:0] state = INIT; reg gap = 0;
  reg [10:0] n = 0; reg [7:0] cmd = 0, register = 0;
  reg [7:0] regs [0:127];          // 32 registers of 4 bytes
  reg [7:0] reply;
  wire [6:0] at = {register[4:0], n[1:0] - 2'd2};
  always @(posedge clk) reply <= register == 5 ? (n[2:0] == 2 ? 8'h01 : 8'h00) : regs[at];
  reg [7:0] rx = 0; reg got = 0;
  always @(posedge clk) begin
    got <= 0;
    if (gap) gap <= 0;
    else if (!cyc) begin
      cyc <= 1;
      case (state)
        INIT: begin we <= 1; adr <= 8'h55; dout <= 8'h80; end
        POLL: begin we <= 0; adr <= 8'h5a; end
        RX:   begin we <= 0; adr <= 8'h5b; end
        TX:   begin we <= 1; adr <= 8'h59; dout <= (cmd == 8'ha0 && n >= 3) ? reply : 8'hff; end
      endcase
    end else if (ack) begin
      cyc <= 0; gap <= 1;
      case (state)
        INIT: state <= POLL;
        POLL: if (din[3]) state <= RX;
        RX:   begin rx <= din; got <= 1; state <= TX; end
        TX:   state <= POLL;
      endcase
    end
    if (got) begin
      if (n == 0) cmd <= rx;
      if (n == 1) register <= rx;
      if (cmd == 8'ha8 && n >= 2 && n < 6) regs[at] <= rx;
      n <= n + 1;
    end
    if (idle) begin n <= 0; cmd <= 0; end
  end

  // A capture memory written at 125 MHz and read at 62.5 MHz, and a generator at 250 MHz.
  reg [7:0] mem [0:1023]; reg [9:0] wa = 0; reg [7:0] q;
  always @(posedge clk125) begin wa <= wa + 1; mem[wa] <= adc; end
  always @(posedge clk) q <= mem[{register[1:0], rx}];
  reg [31:0] phase = 0; reg [15:0] count = 0;
  always @(posedge clk250) begin phase <= phase + {q, 16'h1234}; dac <= phase[31:20]; count <= count + 1; pwm <= count < {q, 8'h00}; end
endmodule
