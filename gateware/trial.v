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
  // A frame begins where it goes low. The end of a frame resets nothing: the last byte of a write
  // is still on its way through the EFB then.
  reg [2:0] css = 3'b111; always @(posedge clk) css <= {css[1:0], cs};
  wire begins = css[2] && !css[1];

  // The registers, 32 of 4 bytes, with the framing of Hantek's:
  //   write: a8, register, 1 to 4 bytes; read: a0, register, a byte that is ignored, then the bytes.
  // The EFB sends what is written to SPITXDR after byte k with byte k + 2, so the first byte of the
  // answer is written after the register, byte 1, and byte k is followed by byte k - 1 of the answer.
  // Each step below is a clock, with little logic between two flip-flops: the speed grade is -4.
  localparam INIT = 0, POLL = 1, RX = 2, TAKE = 3, ADDRESS = 4, LOOK = 5, TX = 6;
  reg [2:0] state = INIT; reg gap = 0;
  reg [3:0] n = 0;                 // the bytes of the frame so far, 15 for more
  reg [7:0] rx = 0, register = 0;
  reg writes = 0, reads = 0;       // the command of the frame
  reg [7:0] regs [0:127];
  reg [6:0] at = 0; reg put = 0;
  reg known = 0, version = 0;      // a register below 20; the byte of register 05 that is 01
  reg [7:0] reply = 0;
  wire [1:0] place = n[1:0] - 2'd2;
  always @(posedge clk) if (put) regs[at] <= rx;
  always @(posedge clk) begin
    gap <= 0; put <= 0;
    case (state)
      TAKE: begin                  // n: the number of this byte
        if (n == 0) begin writes <= rx == 8'ha8; reads <= rx == 8'ha0; end
        if (n == 1) begin register <= rx; known <= rx[7:5] == 0; end
        at <= {register[4:0], place};
        put <= writes && known && n >= 2 && n < 6;
        if (n != 15) n <= n + 1;
        state <= ADDRESS;
      end
      ADDRESS: begin               // n: one more
        if (!put) at <= {register[4:0], place};
        version <= register == 5 && n == 2;
        state <= LOOK;
      end
      LOOK: begin
        reply <= register == 5 ? {7'd0, version} : register == 8'h10 ? q : known ? regs[at] : 8'h00;
        state <= TX;
      end
      default: if (!cyc) begin
        if (!gap) begin
          cyc <= 1;
          we <= state == INIT || state == TX;
          case (state)
            INIT: begin adr <= 8'h55; dout <= 8'h80; end
            POLL: adr <= 8'h5a;
            RX:   adr <= 8'h5b;
            default: begin adr <= 8'h59; dout <= reads && n >= 2 ? reply : 8'hff; end
          endcase
        end
      end else if (ack) begin
        cyc <= 0; gap <= 1;
        case (state)
          POLL: if (din[3]) state <= RX;
          RX:   begin rx <= din; state <= TAKE; end
          default: state <= POLL;
        endcase
      end
    endcase
    if (begins) begin n <= 0; writes <= 0; reads <= 0; end
  end

  // A capture memory written at 125 MHz and read at 62.5 MHz: register 10 reads the byte at the
  // address that the byte before it was, so each byte of a read gives the address of the next.
  reg [7:0] mem [0:1023]; reg [9:0] wa = 0; reg [7:0] q;
  always @(posedge clk125) begin wa <= wa + 1; mem[wa] <= adc; end
  always @(posedge clk) q <= mem[{2'd0, rx}];

  // Two numbers for the generator, as Hantek's registers: 18, the step of the phase, 4 bytes, and
  // 0a, the pulse train, 2 bytes. They cross to 250 MHz whole: a number stands still from its last
  // byte on, `sent` changes a clock (16 ns) later and goes through a synchronizer, and the number is
  // taken then. The next byte comes a byte of the SPI later, some 440 ns, when it is long taken.
  reg [31:0] step = 0; reg [15:0] low = 0;
  reg [1:0] last = 0, sent = 0;    // bit 0: the step, bit 1: the pulse train
  always @(posedge clk) begin
    // A byte each: with an index, step[8 * at[1:0] +: 8], yosys makes a shifter of ten LUTs in a row.
    if (put && at == {5'h18, 2'd0}) step[7:0] <= rx;
    if (put && at == {5'h18, 2'd1}) step[15:8] <= rx;
    if (put && at == {5'h18, 2'd2}) step[23:16] <= rx;
    if (put && at == {5'h18, 2'd3}) step[31:24] <= rx;
    if (put && at == {5'h0a, 2'd0}) low[7:0] <= rx;
    if (put && at == {5'h0a, 2'd1}) low[15:8] <= rx;
    last <= {put && at == {5'h0a, 2'd1}, put && at == {5'h18, 2'd3}};
    sent <= sent ^ last;
  end

  // The generator at 250 MHz, 4 ns. There is one LUT of 4 inputs between two flip-flops, never two:
  // a way from one to the next takes up to 2 ns at the grade -4, and into a carry chain and out of it
  // 1.6 ns. So the phase is added a bit at a time: bit k is k clocks behind bit 0, and what is loaded
  // into it comes k clocks later too, so that a new step is one for the whole phase from one clock to
  // the next.
  reg [2:0] sync0 = 0, sync1 = 0;
  always @(posedge clk250) begin sync0 <= {sync0[1:0], sent[0]}; sync1 <= {sync1[1:0], sent[1]}; end

  reg [31:0] load = 0;             // bit k: bit k of the step is taken
  always @(posedge clk250) load <= {load[30:0], sync0[2] ^ sync0[1]};
  wire [32:0] carry; assign carry[0] = 1'b0;
  wire [11:0] ramp;                // the top 12 bits, brought together again
  genvar k;
  generate for (k = 0; k < 32; k = k + 1) begin : phase
    reg s = 0, p = 0, c = 0;
    always @(posedge clk250) begin
      if (load[k]) s <= step[k];
      p <= p ^ s ^ carry[k];
      c <= (p & s) | (p & carry[k]) | (s & carry[k]);
    end
    assign carry[k + 1] = c;
    if (k == 31) assign ramp[11] = p;
    else if (k >= 20) begin : late
      reg [30 - k:0] d = 0;
      always @(posedge clk250) d <= {d, p};
      assign ramp[k - 20] = d[30 - k];
    end
  end endgenerate
  always @(posedge clk250) dac <= ramp;

  // The pulse train, 65536 clocks: low for the value plus one, high for the rest. Two events make it,
  // the count at the value and the count at its end, each found 2 bits at a time.
  // `near` is the end seen early: a new value is taken as part k of the count goes to 0, so no
  // period is made of two values.
  localparam [15:0] NEAR = 16'hfff5;
  wire [8:0] up, hit, near; assign up[0] = 1'b1; assign hit[0] = 1'b1; assign near[0] = 1'b1;
  reg waits = 0; reg [7:0] take = 0; reg [9:0] ends = 0;
  generate for (k = 0; k < 8; k = k + 1) begin : count
    reg [1:0] v = 0, m = 0; reg c = 0, h = 0, e = 0, same = 0, is_near = 0;
    always @(posedge clk250) begin
      if (take[k]) v <= low[2 * k +: 2];
      m <= {m[1] ^ (m[0] & up[k]), m[0] ^ up[k]};
      c <= m[1] & m[0] & up[k];
      same <= m == v;
      is_near <= m == NEAR[2 * k +: 2];
      h <= hit[k] && same;
      e <= near[k] && is_near;
    end
    assign up[k + 1] = c; assign hit[k + 1] = h; assign near[k + 1] = e;
  end endgenerate
  always @(posedge clk250) begin
    waits <= (sync1[2] ^ sync1[1]) | (waits & ~near[8]);
    take <= {take[6:0], near[8] & waits};
    ends <= {ends[8:0], near[8]};
    pwm <= ~ends[9] & (hit[8] | pwm);
  end
endmodule
