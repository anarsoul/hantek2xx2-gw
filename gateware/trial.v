// Trial of the open tools: the PLL, the EFB with its SPI slave, a block RAM and a few registers.
// The EFB and the framing of the registers are in spi.v.
module top(input clk25, input cs, input [7:0] adc, output reg [11:0] dac, output dacclk, output reg pwm);
  wire clk250, clk125, clk, clkdac;
  EHXPLLJ #(.CLKI_DIV(1), .CLKFB_DIV(10), .CLKOP_DIV(2), .CLKOS_DIV(4), .CLKOS2_DIV(8), .CLKOS3_DIV(2),
    .CLKOP_CPHASE(1), .CLKOS_CPHASE(3), .CLKOS2_CPHASE(7), .CLKOS3_CPHASE(1), .FEEDBK_PATH("CLKOP"))
    pll(.CLKI(clk25), .CLKFB(clk250), .CLKOP(clk250), .CLKOS(clk125), .CLKOS2(clk), .CLKOS3(clkdac),
    .RST(1'b0), .STDBY(1'b0), .PHASESEL0(1'b0), .PHASESEL1(1'b0), .PHASEDIR(1'b0), .PHASESTEP(1'b0), .LOADREG(1'b0),
    .PLLWAKESYNC(1'b0), .RESETM(1'b0), .RESETC(1'b0), .RESETD(1'b0), .ENCLKOP(1'b1), .ENCLKOS(1'b1), .ENCLKOS2(1'b1), .ENCLKOS3(1'b1));
  assign dacclk = clkdac;

  // The registers, 32 of 4 bytes.
  wire [3:0] n; wire [7:0] rx, register; wire known, put; wire [6:0] at;
  reg [7:0] regs [0:127];
  always @(posedge clk) if (put) regs[at] <= rx;
  reg version = 0;                 // the byte of register 05 that is 01
  always @(posedge clk) version <= register == 5 && n == 2;
  spi_registers spi(.clk(clk), .cs(cs), .ready(1'b1), .n(n), .rx(rx), .register(register), .known(known), .at(at), .put(put),
    .answer(register == 5 ? {7'd0, version} : register == 8'h10 ? q : known ? regs[at] : 8'h00));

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
    // The carry as a LUT of its own: yosys makes it of two in a row, to share one with is_near.
    wire full; LUT4 #(.INIT(16'h8080)) carries(.A(m[0]), .B(m[1]), .C(up[k]), .D(1'b0), .Z(full));
    always @(posedge clk250) begin
      if (take[k]) v <= low[2 * k +: 2];
      m <= {m[1] ^ (m[0] & up[k]), m[0] ^ up[k]};
      c <= full;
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
